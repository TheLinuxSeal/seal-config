//! A language server: editors start `sealconf lsp` and exchange JSON messages with
//! it to show mistakes, suggestions and descriptions while a file is being edited.
//!
//! <https://microsoft.github.io/language-server-protocol/>

use crate::folder::{Configs, Importer, imports};
use sealconf::{
    ConfigFiles, Declaration, Diagnostic, Error, Mount, Outline, Pos, Source, SuggestionKind,
};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc;

const ERROR: u8 = 1;
const INFORMATION: u8 = 3;

/// The most configs to check an imported file with.
const MAX_IMPORTERS: usize = 20;

// Error codes from JSON-RPC and LSP.
const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const NOT_INITIALIZED: i32 = -32002;

/// Runs until the editor closes the connection or asks the server to exit.
pub fn serve() -> ExitCode {
    let (sender, messages) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        // Any failure here means that the connection is unusable, so just stop.
        while let Ok(Some(body)) = read_message(&mut input) {
            if sender.send(body).is_err() {
                break;
            }
        }
    });

    let mut server = Server::default();
    while let Ok(first) = messages.recv() {
        // Handle everything that is waiting before checking any files, so that
        // quick typing does not leave a queue of outdated checks.
        for body in std::iter::once(first).chain(messages.try_iter()) {
            server.receive(&body);
            if server.exit {
                break;
            }
        }
        if !server.exit {
            server.check_changed();
        }
        if server.send_all(&mut io::stdout().lock()).is_err() || server.exit {
            break;
        }
    }
    match server.state {
        State::ShutDown => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

/// Reads one message's body. Returns `None` at the end of the input.
fn read_message(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("Content-Length")
        {
            length = value.trim().parse::<u64>().ok();
        }
    }
    let length = length.ok_or(io::ErrorKind::InvalidData)?;
    let mut body = Vec::new();
    if input.take(length).read_to_end(&mut body)? as u64 != length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(body))
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Starting,
    Running,
    ShutDown,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Template,
    Config,
}

struct Document {
    /// `None` if the document is not a file, such as one that was never saved.
    path: Option<PathBuf>,
    /// The same without symbolic links.
    real: Option<PathBuf>,
    /// `None` for files that are not checked, such as compiled ones.
    kind: Option<Kind>,
    text: String,
    version: Value,
    /// For templates: what the last version without mistakes declared. Files have
    /// mistakes most of the time while they are being edited.
    outline: Option<Rc<Outline>>,
    /// For configs: the paths in its imports.
    imports: Vec<String>,
    /// For imported configs: where the contents went when it was last checked, in case
    /// the file that imports it has a mistake now.
    mount: Mount,
    /// For configs: every file that the last check read.
    sources: HashSet<PathBuf>,
}

impl Document {
    fn set_text(&mut self, text: &str, version: &Value) {
        if self.kind == Some(Kind::Config) {
            self.imports = imports(text);
        }
        self.text = text.to_string();
        self.version = version.clone();
        if self.kind == Some(Kind::Template)
            && let Ok(outline) = Outline::new(text)
        {
            self.outline = Some(outline.into());
        }
    }
}

#[derive(Default)]
struct Server {
    state: State,
    exit: bool,
    outbox: Vec<Value>,
    /// Open documents by URI.
    documents: HashMap<String, Document>,
    /// Documents to check once all waiting messages are handled.
    changed: BTreeSet<String>,
    root: Option<PathBuf>,
    /// The template for configs that have none of their own, from the settings.
    default_template: Option<PathBuf>,
    configs: Configs,
    /// Whether the editor can show other places next to a mistake.
    related: bool,
    /// Whether the editor can show formatted descriptions.
    markdown: bool,
}

/// What a request about a place in a document needs to know.
struct Located<'a> {
    uri: String,
    text: &'a str,
    pos: Pos,
    is_template: bool,
    /// The URI and text of the template, which is the document itself if that is one.
    template: Option<(String, String)>,
    outline: Option<Rc<Outline>>,
    mount: Mount,
}

/// A template that a config is checked against.
struct Template {
    uri: String,
    name: String,
    text: Result<String, String>,
}

/// One of the configs that a file is part of: itself, or one that imports it.
struct View {
    template: Template,
    config: ConfigFiles,
    /// The index of the file in the config. `None` if the config has mistakes that hide
    /// its import.
    file: Option<usize>,
}

impl View {
    /// Where the contents of the file go.
    fn mount(&self) -> Option<Mount> {
        self.config.mount(self.file?)
    }
}

impl Server {
    fn receive(&mut self, body: &[u8]) {
        let Ok(message) = serde_json::from_slice::<Value>(body) else {
            self.fail(&Value::Null, PARSE_ERROR, "invalid JSON");
            return;
        };
        // Messages without a method are answers, and this server asks nothing.
        let Some(method) = message["method"].as_str() else {
            return;
        };
        match message.get("id") {
            Some(id) => self.request(id, method, &message["params"]),
            None => self.notification(method, &message["params"]),
        }
    }

    fn request(&mut self, id: &Value, method: &str, params: &Value) {
        match (method, &self.state) {
            ("initialize", State::Starting) => {
                self.initialize(params);
                self.reply(
                    id,
                    json!({
                        "capabilities": {
                            "positionEncoding": "utf-16",
                            // Editors send the whole text after every change.
                            "textDocumentSync": { "openClose": true, "change": 1 },
                            "completionProvider": { "triggerCharacters": [".", "[", "/", "\""] },
                            "definitionProvider": true,
                            "hoverProvider": true,
                        },
                        "serverInfo": {
                            "name": "sealconf",
                            "version": env!("CARGO_PKG_VERSION"),
                        },
                    }),
                );
            }
            (_, State::Starting) => self.fail(id, NOT_INITIALIZED, "not initialized"),
            ("initialize", _) => self.fail(id, INVALID_REQUEST, "already initialized"),
            (_, State::ShutDown) => self.fail(id, INVALID_REQUEST, "already shut down"),
            ("shutdown", _) => {
                self.state = State::ShutDown;
                self.reply(id, Value::Null);
            }
            ("textDocument/completion", _) => {
                let result = self.suggest(params).unwrap_or_default();
                self.reply(id, result.into());
            }
            ("textDocument/definition", _) => {
                let result = self.declarations(params).unwrap_or_default();
                self.reply(id, result.into());
            }
            ("textDocument/hover", _) => {
                let result = self.describe(params).unwrap_or_default();
                self.reply(id, result);
            }
            _ => self.fail(id, METHOD_NOT_FOUND, &format!("unknown method: {method}")),
        }
    }

    fn initialize(&mut self, params: &Value) {
        self.state = State::Running;
        let folder = &params["workspaceFolders"][0]["uri"];
        self.root = folder
            .as_str()
            .or(params["rootUri"].as_str())
            .and_then(uri_to_path);
        self.related = params["capabilities"]["textDocument"]["publishDiagnostics"]["relatedInformation"]
            == true;
        let formats = &params["capabilities"]["textDocument"]["hover"]["contentFormat"];
        self.markdown = formats
            .as_array()
            .is_some_and(|all| all.iter().any(|format| format == "markdown"));
        self.configure(&params["initializationOptions"]);
    }

    fn configure(&mut self, settings: &Value) {
        let template = settings["template"]
            .as_str()
            .filter(|path| !path.is_empty());
        self.default_template = template.map(|path| match &self.root {
            Some(root) => root.join(path),
            None => path.into(),
        });
    }

    fn notification(&mut self, method: &str, params: &Value) {
        if method == "exit" {
            self.exit = true;
        }
        if self.state != State::Running {
            return;
        }
        let document = &params["textDocument"];
        let uri = document["uri"].as_str().unwrap_or_default();
        match method {
            "textDocument/didOpen" => {
                let Some(text) = document["text"].as_str() else {
                    return;
                };
                let path = uri_to_path(uri);
                let mut opened = Document {
                    real: path
                        .as_ref()
                        .map(|path| sealconf::real_path(path).unwrap_or_else(|_| path.clone())),
                    path,
                    kind: kind_of(uri),
                    text: String::new(),
                    version: Value::Null,
                    outline: None,
                    imports: Vec::new(),
                    mount: Mount::default(),
                    sources: HashSet::new(),
                };
                opened.set_text(text, &document["version"]);
                self.documents.insert(uri.to_string(), opened);
                self.mark_changed(uri);
            }
            "textDocument/didChange" => {
                let changes = params["contentChanges"].as_array();
                let text = changes.and_then(|all| all.last()?["text"].as_str());
                if let (Some(opened), Some(text)) = (self.documents.get_mut(uri), text) {
                    let before = opened.imports.clone();
                    opened.set_text(text, &document["version"]);
                    if before == opened.imports {
                        self.mark_changed(uri);
                    } else {
                        // This may change what other files are part of.
                        self.mark_all_changed();
                    }
                }
            }
            "textDocument/didClose" => {
                self.mark_changed(uri);
                self.changed.remove(uri);
                if self.documents.remove(uri).is_some() {
                    self.publish(uri, &Value::Null, &[]);
                }
            }
            "workspace/didChangeConfiguration" => {
                // Some editors send settings that do not mention this server.
                if let Some(settings) = params["settings"].get("sealconf") {
                    self.configure(settings);
                    self.mark_all_changed();
                }
            }
            "workspace/didChangeWatchedFiles" => {
                self.configs.forget();
                self.mark_all_changed();
            }
            _ => {}
        }
    }

    fn mark_all_changed(&mut self) {
        self.changed = self.documents.keys().cloned().collect();
    }

    /// Marks a document for checking, and the configs that may depend on it.
    fn mark_changed(&mut self, uri: &str) {
        let Some(document) = self.documents.get(uri) else {
            return;
        };
        match document.kind {
            Some(Kind::Template) => self.mark_all_changed(),
            Some(Kind::Config) => {
                let Some(path) = &document.real else {
                    self.changed.insert(uri.to_string());
                    return;
                };
                let depends = |document: &Document| document.sources.contains(path);
                let depending = self.documents.iter().filter(|(_, other)| depends(other));
                let uris = depending.map(|(uri, _)| uri.clone());
                self.changed.extend(uris.chain([uri.to_string()]));
            }
            None => {}
        }
    }

    fn check_changed(&mut self) {
        for uri in std::mem::take(&mut self.changed) {
            let Some(document) = self.documents.get(&uri) else {
                continue;
            };
            let version = document.version.clone();
            let found = match document.kind {
                Some(Kind::Template) => self.check_template(document),
                Some(Kind::Config) => {
                    let views = self.views(document);
                    let found = self.check_config(&uri, document, &views);
                    let files = views.iter().flat_map(|view| view.config.files());
                    let sources = files.map(|file| file.path.clone()).collect();
                    let mount = views.first().and_then(View::mount);
                    if let Some(document) = self.documents.get_mut(&uri) {
                        document.sources = sources;
                        document.mount = mount.unwrap_or(std::mem::take(&mut document.mount));
                    }
                    found
                }
                None => continue,
            };
            self.publish(&uri, &version, &found);
        }
    }

    fn locate(&self, params: &Value) -> Option<Located<'_>> {
        let uri = params["textDocument"]["uri"].as_str()?;
        let document = self.documents.get(uri)?;
        let is_template = document.kind? == Kind::Template;
        let (template, mount) = if is_template {
            let template = (uri.to_string(), document.text.clone());
            (Some(template), Mount::default())
        } else {
            let view = self.views(document).into_iter().next();
            let mount = view.as_ref().and_then(View::mount);
            let template = view.map(|view| view.template);
            (
                template.and_then(|found| Some((found.uri, found.text.ok()?))),
                mount.unwrap_or_else(|| document.mount.clone()),
            )
        };
        let outline = template
            .as_ref()
            .and_then(|(uri, text)| match self.documents.get(uri) {
                Some(open) => open.outline.clone(),
                None => Outline::new(text).ok().map(Rc::new),
            });
        Some(Located {
            uri: uri.to_string(),
            text: &document.text,
            pos: position(&document.text, &params["position"])?,
            is_template,
            template,
            outline,
            mount,
        })
    }

    fn suggest(&self, params: &Value) -> Option<Vec<Value>> {
        let at = self.locate(params)?;
        if !at.is_template
            && let Some(typed) = sealconf::unfinished_import(at.text, at.pos)
        {
            return self.suggest_files(&at, typed);
        }
        let outline = at.outline.as_deref();
        if let Some(outline) = outline
            && let Some((typed, found)) =
                sealconf::suggest_string(at.text, at.pos, outline, &at.mount)
        {
            // Editors may not see a value with a space or a `-` as one word.
            let replaced = typed_range(&at, typed);
            let show = |(index, suggestion): (usize, sealconf::Suggestion)| {
                json!({
                    "label": suggestion.name,
                    "kind": 12,
                    "detail": suggestion.detail,
                    "filterText": suggestion.name,
                    "sortText": format!("{index:06}"),
                    "textEdit": { "range": replaced, "newText": suggestion.text },
                })
            };
            return Some(found.into_iter().enumerate().map(show).collect());
        }
        let found = sealconf::suggest(at.text, at.pos, at.is_template, outline, &at.mount);
        let show = |(index, suggestion): (usize, &sealconf::Suggestion)| {
            let kind = match suggestion.kind {
                SuggestionKind::Function => 3,
                SuggestionKind::Field => 5,
                SuggestionKind::Variable => 6,
                SuggestionKind::Object => 9,
                SuggestionKind::Value => 12,
                SuggestionKind::Keyword => 14,
            };
            let mut item = json!({
                "label": suggestion.name,
                "insertText": suggestion.text,
                "kind": kind,
                "detail": suggestion.detail,
                // Keeps the order of the template.
                "sortText": format!("{index:06}"),
            });
            if let Some(comment) = &suggestion.comment {
                item["documentation"] = comment.as_str().into();
            }
            item
        };
        Some(found.iter().enumerate().map(show).collect())
    }

    /// Suggests the folders and configs that the path of an import could lead to.
    fn suggest_files(&self, at: &Located, typed: &str) -> Option<Vec<Value>> {
        let own = self.documents.get(&at.uri)?.real.as_ref()?;
        let (folder, name) = match typed.rsplit_once('/') {
            Some((folder, name)) if folder.starts_with('.') => (format!("{folder}/"), name),
            Some(_) => return None,
            None => (String::new(), typed),
        };
        let mut found = Vec::new();
        if folder.is_empty() {
            found.extend([("./".to_string(), true), ("../".to_string(), true)]);
        } else {
            for entry in std::fs::read_dir(own.parent()?.join(&folder))
                .ok()?
                .flatten()
            {
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let path = entry.path();
                if path.is_dir() && !name.starts_with('.') {
                    found.push((name + "/", true));
                } else if name.ends_with(".slcf")
                    && sealconf::real_path(&path).is_ok_and(|path| path != *own)
                {
                    found.push((name, false));
                }
            }
        }
        found.sort();
        let replaced = typed_range(at, name);
        let show = |(name, is_folder): (String, bool)| {
            json!({
                "label": name,
                "kind": if is_folder { 19 } else { 17 },
                "filterText": name,
                "textEdit": { "range": replaced, "newText": name },
            })
        };
        Some(found.into_iter().map(show).collect())
    }

    fn describe(&self, params: &Value) -> Option<Value> {
        let at = self.locate(params)?;
        let outline = at.outline.as_deref();
        let found = sealconf::describe(at.text, at.pos, at.is_template, outline, &at.mount)?;
        let mut value = found.code;
        if self.markdown {
            value = format!("```sealconf\n{value}\n```");
        }
        for more in [found.comment.as_deref(), found.note].into_iter().flatten() {
            value += &format!("\n\n{more}");
        }
        let kind = if self.markdown {
            "markdown"
        } else {
            "plaintext"
        };
        Some(json!({
            "contents": { "kind": kind, "value": value },
            "range": {
                "start": range(at.text, found.start)["start"],
                "end": range(at.text, found.end)["start"],
            },
        }))
    }

    fn declarations(&self, params: &Value) -> Option<Vec<Value>> {
        let at = self.locate(params)?;
        if !at.is_template
            && let Some(file) = self.imported_file(&at)
        {
            return Some(vec![file]);
        }
        let outline = at.outline.as_deref();
        let found = sealconf::declarations(at.text, at.pos, at.is_template, outline, &at.mount);
        let show = |place: &Declaration| {
            let (uri, text) = match &at.template {
                Some((uri, text)) if place.in_template => (uri, text.as_str()),
                _ => (&at.uri, at.text),
            };
            json!({ "uri": uri, "range": range(text, place.pos) })
        };
        Some(found.iter().map(show).collect())
    }

    /// The start of the file that the import at a position leads to.
    fn imported_file(&self, at: &Located) -> Option<Value> {
        let imports = sealconf::import_paths(at.text);
        let here = |import: &&sealconf::ImportPath| import.start <= at.pos && at.pos <= import.end;
        let import = imports.iter().find(here)?;
        let folder = self.documents.get(&at.uri)?.real.as_ref()?.parent()?;
        let path = sealconf::real_path(&folder.join(&import.path)).ok()?;
        path.is_file().then(|| {
            let start = json!({ "line": 0, "character": 0 });
            json!({ "uri": self.uri_of(&path), "range": { "start": start, "end": start } })
        })
    }

    fn check_template(&self, document: &Document) -> Vec<Value> {
        let result =
            sealconf::parse_template(&document.text).and_then(|ast| sealconf::check_template(&ast));
        let show = |e: Error| diagnostic(&document.text, e.pos, ERROR, &e.message);
        result.err().map(show).into_iter().collect()
    }

    /// Checks a config as part of every config that it belongs to.
    fn check_config(&self, uri: &str, document: &Document, views: &[View]) -> Vec<Value> {
        let text = &document.text;
        let syntax = sealconf::parse_config(text).err();
        let only_syntax = |reason: &str| match &syntax {
            Some(error) => diagnostic(text, error.pos, ERROR, &error.message),
            // Say so, or it would look as if the config had no mistakes.
            None => {
                let message = format!("only the syntax was checked, because {reason}");
                diagnostic(text, Pos::START, INFORMATION, &message)
            }
        };
        if views.is_empty() {
            let name = match &document.path {
                Some(path) => format!("`{}`", file_name(&path.with_extension("slcft"))),
                None => "a template".to_string(),
            };
            return vec![only_syntax(&format!(
                "{name} was not found next to this file"
            ))];
        }

        // The same mistake often appears in several views.
        let mut found: Vec<(Value, Vec<String>)> = Vec::new();
        for view in views {
            let name = file_name(&view.config.files()[0].path);
            for value in self.check_view(uri, text, view, &only_syntax) {
                match found.iter_mut().find(|(other, _)| {
                    ["range", "message"]
                        .iter()
                        .all(|key| other[key] == value[key])
                }) {
                    Some((_, names)) => names.push(name.clone()),
                    None => found.push((value, vec![name.clone()])),
                }
            }
        }
        let show = |(mut value, names): (Value, Vec<String>)| {
            if names.len() < views.len()
                && let Some(message) = value["message"].as_str()
            {
                let first_line = message.find('\n').unwrap_or(message.len());
                let (problem, notes) = message.split_at(first_line);
                let names = names.join(", ");
                let message = format!("{problem} (when imported by {names}){notes}");
                value["message"] = message.into();
            }
            value
        };
        found.into_iter().map(show).collect()
    }

    /// Finds the mistakes of a config that have to do with one of its files.
    fn check_view(
        &self,
        uri: &str,
        text: &str,
        view: &View,
        only_syntax: &dyn Fn(&str) -> Value,
    ) -> Vec<Value> {
        let View {
            template, config, ..
        } = view;
        let template_text = match &template.text {
            Ok(text) => text,
            Err(reason) => {
                let message = format!("cannot read the template `{}`: {reason}", template.name);
                return vec![diagnostic(text, Pos::START, ERROR, &message)];
            }
        };
        let name = |file: usize| file_name(&config.files()[file].path);
        let Some(file) = view.file else {
            let reason = format!("`{}`, which imports this file, has a mistake", name(0));
            return vec![only_syntax(&reason)];
        };
        let Err(errors) = sealconf::load_files(template_text, config) else {
            return Vec::new();
        };
        let concerns = |error: &&Diagnostic| {
            file == 0
                || error.source == Source::Config(file)
                || error.notes.iter().any(|note| note.file == file)
        };
        let mut found: Vec<Value> = errors
            .iter()
            .filter(concerns)
            .map(|error| self.config_diagnostic(uri, view, file, template_text, error))
            .collect();
        // Nothing else is checked until these mistakes are corrected.
        let stopped = match errors.first() {
            _ if file == 0 || !found.is_empty() => None,
            Some(error) if error.source == Source::Template && error.notes.is_empty() => {
                Some(template.name.clone())
            }
            _ => match config.errors().first().map(|error| error.source) {
                Some(Source::Config(file)) => Some(name(file)),
                _ => None,
            },
        };
        if let Some(name) = stopped {
            found.push(only_syntax(&format!("`{name}` has a mistake")));
        }
        found
    }

    /// Finds the configs that a config belongs to. A config with a template of its own
    /// belongs only to itself. Empty if there is no template.
    fn views(&self, document: &Document) -> Vec<View> {
        let own = |path: &PathBuf| self.read_template(&path.with_extension("slcft"), false);
        let default = || self.read_template(self.default_template.as_deref()?, true);
        let alone = |template| View {
            template,
            config: self.read_files(document.real.as_ref(), &document.text),
            file: Some(0),
        };
        if let Some(template) = document.path.as_ref().and_then(own) {
            return vec![alone(template)];
        }
        let mut views = Vec::new();
        for root in document.real.iter().flat_map(|path| self.roots(path)) {
            let Some(template) = own(&root).or_else(default) else {
                continue;
            };
            let Some(text) = self.read_text(&root) else {
                continue;
            };
            let config = self.read_files(Some(&root), &text);
            let files = config.files();
            let file = files
                .iter()
                .position(|file| Some(&file.path) == document.real.as_ref());
            views.push(View {
                template,
                config,
                file,
            });
        }
        if views.is_empty() {
            views.extend(default().map(alone));
        }
        views
    }

    /// Finds the configs that import a file, directly or through others, and that
    /// either have a template of their own or are not imported themselves.
    fn roots(&self, file: &Path) -> Vec<PathBuf> {
        let configs = self.importers(file);
        let mut roots = BTreeSet::new();
        let mut seen = HashSet::from([file.to_path_buf()]);
        let mut queue = vec![file.to_path_buf()];
        while let Some(file) = queue.pop() {
            let mut is_imported = false;
            for importer in configs.iter().filter(|config| config.leads_to(&file)) {
                is_imported = true;
                if !seen.insert(importer.path.clone()) {
                    continue;
                }
                if importer.path.with_extension("slcft").is_file() {
                    roots.insert(importer.path.clone());
                } else {
                    queue.push(importer.path.clone());
                }
            }
            if !is_imported && seen.len() > 1 {
                roots.insert(file);
            }
        }
        roots.remove(file);
        roots.into_iter().take(MAX_IMPORTERS).collect()
    }

    /// The configs that could import a file, as they are in the editor if they are open.
    fn importers(&self, file: &Path) -> Vec<Importer> {
        let mut found = self.configs.around(file, self.root.as_deref());
        for document in self.documents.values() {
            if let (Some(path), Some(Kind::Config)) = (&document.real, document.kind) {
                found.retain(|importer| importer.path != *path);
                found.push(Importer {
                    path: path.clone(),
                    imports: document.imports.clone(),
                });
            }
        }
        found
    }

    /// Reads a config and what it imports, preferring what is open in the editor over
    /// what is saved.
    fn read_files(&self, path: Option<&PathBuf>, text: &str) -> ConfigFiles {
        let Some(path) = path else {
            return ConfigFiles::single(text);
        };
        ConfigFiles::read(path.clone(), text, |path| {
            let (path, bytes) = sealconf::read_import(path)?;
            let open = self.open_file(&path);
            let bytes = open.map_or(bytes, |(_, open)| open.text.clone().into_bytes());
            Ok((path, bytes))
        })
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        match self.open_file(path) {
            Some((_, document)) => Some(document.text.clone()),
            None => std::fs::read_to_string(path).ok(),
        }
    }

    /// The open document for a real path, with its URI.
    fn open_file(&self, path: &Path) -> Option<(&String, &Document)> {
        let mut documents = self.documents.iter();
        documents.find(|(_, document)| document.real.as_deref() == Some(path))
    }

    fn uri_of(&self, path: &Path) -> String {
        self.open_file(path)
            .map_or_else(|| path_to_uri(path), |(uri, _)| uri.clone())
    }

    /// Shows a mistake in one of the files of a config: where it is, or else where this
    /// file led to it.
    fn config_diagnostic(
        &self,
        own_uri: &str,
        view: &View,
        shown: usize,
        template_text: &str,
        found: &Diagnostic,
    ) -> Value {
        let View {
            template, config, ..
        } = view;
        let text = &config.files()[shown].text;
        let name = |file: usize| file_name(&config.files()[file].path);
        let error = &found.error;
        // For a mistake in an imported file, the last note is the import that leads to it.
        let mut notes = found.notes.iter().filter(|note| note.file == shown);
        let here = match found.source {
            Source::Template => notes.next(),
            Source::Config(_) => notes.next_back(),
        };
        let here = here.map_or(Pos::START, |note| note.error.pos);
        let mut related = Vec::new();
        let mut places = Vec::new();
        let mut elsewhere = |uri: String, text: &str, error: &Error| {
            related.push(json!({
                "location": { "uri": uri, "range": range(text, error.pos) },
                "message": error.message,
            }));
        };
        let uri = |file: usize| match file == shown {
            true => own_uri.to_string(),
            false => self.uri_of(&config.files()[file].path),
        };
        let (pos, mut message) = match found.source {
            Source::Config(file) if file == shown => (error.pos, error.message.clone()),
            Source::Config(file) => {
                elsewhere(uri(file), &config.files()[file].text, error);
                (here, format!("{}:{error}", name(file)))
            }
            Source::Template => {
                elsewhere(template.uri.clone(), template_text, error);
                (here, format!("{}:{error}", template.name))
            }
        };
        for note in &found.notes {
            elsewhere(uri(note.file), &config.files()[note.file].text, &note.error);
            places.push(match note.file == shown {
                true => format!("\nnote: {}", note.error),
                false => format!("\nnote: {}:{}", name(note.file), note.error),
            });
        }
        if !self.related {
            message += &places.concat();
        }
        let mut result = diagnostic(text, pos, ERROR, &message);
        if self.related && !related.is_empty() {
            result["relatedInformation"] = related.into();
        }
        result
    }

    /// Reads a template, preferring what is open in the editor over what is saved.
    /// Returns `None` if there is no such file, unless it is `required`.
    fn read_template(&self, path: &Path, required: bool) -> Option<Template> {
        let name = file_name(path);
        let open = self
            .documents
            .iter()
            .find(|(_, document)| document.path.as_deref() == Some(path));
        if let Some((uri, document)) = open {
            return Some(Template {
                uri: uri.clone(),
                name,
                text: Ok(document.text.clone()),
            });
        }
        let text = match std::fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !required => return None,
            Err(e) => Err(e.to_string()),
            Ok(bytes) => sealconf::decode(&bytes)
                .map(str::to_string)
                .map_err(|e| e.message),
        };
        Some(Template {
            uri: path_to_uri(path),
            name,
            text,
        })
    }

    fn reply(&mut self, id: &Value, result: Value) {
        self.outbox
            .push(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn fail(&mut self, id: &Value, code: i32, message: &str) {
        self.outbox.push(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message },
        }));
    }

    /// Replaces everything the editor shows for a document.
    fn publish(&mut self, uri: &str, version: &Value, diagnostics: &[Value]) {
        let mut params = json!({ "uri": uri, "diagnostics": diagnostics });
        if version.is_i64() {
            params["version"] = version.clone();
        }
        self.outbox.push(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": params,
        }));
    }

    fn send_all(&mut self, output: &mut impl Write) -> io::Result<()> {
        for message in self.outbox.drain(..) {
            let body = message.to_string();
            write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())?;
        }
        output.flush()
    }
}

fn diagnostic(text: &str, pos: Pos, severity: u8, message: &str) -> Value {
    json!({
        "range": range(text, pos),
        "severity": severity,
        "source": "sealconf",
        "message": message,
    })
}

/// The range of the token at a position, in the units of the protocol: lines and
/// columns start at 0, and columns count UTF-16 code units.
fn range(text: &str, pos: Pos) -> Value {
    let line = text.split('\n').nth(pos.line - 1).unwrap_or_default();
    let line = line.strip_suffix('\r').unwrap_or(line);
    let start = line
        .char_indices()
        .nth(pos.col - 1)
        .map_or(line.len(), |(index, _)| index);
    let (before, rest) = line.split_at(start);
    let units = |text: &str| text.encode_utf16().count();
    let first = units(before);
    let last = first + units(&rest[..token_length(rest)]);
    json!({
        "start": { "line": pos.line - 1, "character": first },
        "end": { "line": pos.line - 1, "character": last },
    })
}

/// The range of what has been typed before a position, on the same line.
fn typed_range(at: &Located, typed: &str) -> Value {
    let start = Pos {
        line: at.pos.line,
        col: at.pos.col - typed.chars().count(),
    };
    json!({
        "start": range(at.text, start)["start"],
        "end": range(at.text, at.pos)["start"],
    })
}

/// The opposite of `range`: converts a position from the protocol. Positions after
/// the end of a line mean its end.
fn position(text: &str, position: &Value) -> Option<Pos> {
    let number = |name: &str| usize::try_from(position[name].as_u64()?).ok();
    let (line, character) = (number("line")?, number("character")?);
    let content = text.split('\n').nth(line)?;
    let content = content.strip_suffix('\r').unwrap_or(content);
    let mut units = 0;
    let before = content.chars().take_while(|c| {
        units += c.len_utf16();
        units <= character
    });
    Some(Pos {
        line: line + 1,
        col: before.count() + 1,
    })
}

/// The length in bytes of the token that a line's text starts with.
fn token_length(text: &str) -> usize {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let run = |text: &str| text.find(|c| !is_word(c)).unwrap_or(text.len());
    let Some(first) = text.chars().next() else {
        return 0;
    };
    match first {
        '"' => {
            let mut escaped = false;
            for (index, c) in text.char_indices().skip(1) {
                if c == '"' && !escaped {
                    return index + 1;
                }
                escaped = c == '\\' && !escaped;
            }
            text.len()
        }
        '$' => 1 + run(&text[1..]),
        '0'..='9' => {
            let whole = run(text);
            let fraction = text[whole..].strip_prefix('.').map_or(0, run);
            whole + if fraction > 0 { 1 + fraction } else { 0 }
        }
        c if is_word(c) => run(text),
        c => c.len_utf8(),
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn kind_of(uri: &str) -> Option<Kind> {
    match uri.rsplit_once('.')?.1 {
        "slcft" => Some(Kind::Template),
        "slcf" => Some(Kind::Config),
        _ => None,
    }
}

/// Converts a `file:` URI to a path. Returns `None` for anything else.
fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let encoded = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut rest = encoded.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        let digit = |index: usize| (*after.get(index)? as char).to_digit(16);
        if byte == b'%'
            && let (Some(high), Some(low)) = (digit(0), digit(1))
        {
            bytes.push((high * 16 + low) as u8);
            rest = &after[2..];
        } else {
            bytes.push(byte);
            rest = after;
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    if !cfg!(windows) {
        return path.starts_with('/').then(|| path.into());
    }
    // `/c:/folder` is a drive, and `server/folder` is on the network. Editors do
    // not agree on the case of drive letters.
    Some(match path.strip_prefix('/') {
        Some(local) if local.as_bytes().get(1) == Some(&b':') => {
            format!("{}{}", local[..1].to_ascii_uppercase(), &local[1..]).into()
        }
        _ => format!("//{path}").into(),
    })
}

fn path_to_uri(path: &Path) -> String {
    let mut path = path.to_string_lossy().into_owned();
    if cfg!(windows) {
        path = path.replace('\\', "/");
    }
    let mut uri = String::from(match path.strip_prefix("//") {
        Some(network) if cfg!(windows) => {
            path = network.to_string();
            "file://"
        }
        _ if path.starts_with('/') => "file://",
        _ => "file:///",
    });
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri += &format!("%{byte:02X}");
        }
    }
    uri
}
