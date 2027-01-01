//! A language server: editors start `sealconf lsp` and exchange JSON messages with
//! it to show mistakes, suggestions and descriptions while a file is being edited.
//!
//! <https://microsoft.github.io/language-server-protocol/>

use sealconf::{ConfigFiles, Declaration, Diagnostic, Error, Outline, Pos, Source, SuggestionKind};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::mpsc;

const ERROR: u8 = 1;
const INFORMATION: u8 = 3;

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
    /// `None` for files that are not checked, such as compiled ones.
    kind: Option<Kind>,
    text: String,
    version: Value,
    /// For templates: what the last version without mistakes declared. Files have
    /// mistakes most of the time while they are being edited.
    outline: Option<Rc<Outline>>,
}

impl Document {
    fn set_text(&mut self, text: &str, version: &Value) {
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
}

/// A template that a config is checked against.
struct Template {
    uri: String,
    name: String,
    text: Result<String, String>,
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
                            "completionProvider": { "triggerCharacters": [".", "["] },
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
                let mut opened = Document {
                    path: uri_to_path(uri),
                    kind: kind_of(uri),
                    text: String::new(),
                    version: Value::Null,
                    outline: None,
                };
                opened.set_text(text, &document["version"]);
                self.documents.insert(uri.to_string(), opened);
                self.mark_changed(uri);
            }
            "textDocument/didChange" => {
                let changes = params["contentChanges"].as_array();
                let text = changes.and_then(|all| all.last()?["text"].as_str());
                if let (Some(opened), Some(text)) = (self.documents.get_mut(uri), text) {
                    opened.set_text(text, &document["version"]);
                    self.mark_changed(uri);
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
            "workspace/didChangeWatchedFiles" => self.mark_all_changed(),
            _ => {}
        }
    }

    fn mark_all_changed(&mut self) {
        self.changed = self.documents.keys().cloned().collect();
    }

    /// Marks a document for checking, and the configs that may depend on it.
    fn mark_changed(&mut self, uri: &str) {
        let kind = self.documents.get(uri).and_then(|document| document.kind);
        match kind {
            Some(Kind::Template) => self.mark_all_changed(),
            Some(Kind::Config) => {
                self.changed.insert(uri.to_string());
            }
            None => {}
        }
    }

    fn check_changed(&mut self) {
        for uri in std::mem::take(&mut self.changed) {
            let Some(document) = self.documents.get(&uri) else {
                continue;
            };
            let found = match document.kind {
                Some(Kind::Template) => self.check_template(document),
                Some(Kind::Config) => self.check_config(&uri, document),
                None => continue,
            };
            let version = document.version.clone();
            self.publish(&uri, &version, &found);
        }
    }

    fn locate(&self, params: &Value) -> Option<Located<'_>> {
        let uri = params["textDocument"]["uri"].as_str()?;
        let document = self.documents.get(uri)?;
        let is_template = document.kind? == Kind::Template;
        let template = if is_template {
            Some((uri.to_string(), document.text.clone()))
        } else {
            let found = self.find_template(document);
            found.and_then(|found| Some((found.uri, found.text.ok()?)))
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
        })
    }

    fn suggest(&self, params: &Value) -> Option<Vec<Value>> {
        let at = self.locate(params)?;
        let found = sealconf::suggest(at.text, at.pos, at.is_template, at.outline.as_deref());
        let show = |(index, suggestion): (usize, &sealconf::Suggestion)| {
            let kind = match suggestion.kind {
                SuggestionKind::Function => 3,
                SuggestionKind::Field => 5,
                SuggestionKind::Variable => 6,
                SuggestionKind::Object => 9,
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

    fn describe(&self, params: &Value) -> Option<Value> {
        let at = self.locate(params)?;
        let found = sealconf::describe(at.text, at.pos, at.is_template, at.outline.as_deref())?;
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
        let outline = at.outline.as_deref();
        let found = sealconf::declarations(at.text, at.pos, at.is_template, outline);
        let show = |place: &Declaration| {
            let (uri, text) = match &at.template {
                Some((uri, text)) if place.in_template => (uri, text.as_str()),
                _ => (&at.uri, at.text),
            };
            json!({ "uri": uri, "range": range(text, place.pos) })
        };
        Some(found.iter().map(show).collect())
    }

    fn check_template(&self, document: &Document) -> Vec<Value> {
        let result =
            sealconf::parse_template(&document.text).and_then(|ast| sealconf::check_template(&ast));
        let show = |e: Error| diagnostic(&document.text, e.pos, ERROR, &e.message);
        result.err().map(show).into_iter().collect()
    }

    fn check_config(&self, uri: &str, document: &Document) -> Vec<Value> {
        let text = &document.text;
        let Some(template) = self.find_template(document) else {
            // Without a template, only the syntax can be checked. Say so, or it
            // would look as if the config had no mistakes.
            let (pos, level, message) = match sealconf::parse_config(text) {
                Err(error) => (error.pos, ERROR, error.message),
                Ok(_) => {
                    let name = match &document.path {
                        Some(path) => format!("`{}`", file_name(&path.with_extension("slcft"))),
                        None => "a template".to_string(),
                    };
                    let message = format!(
                        "only the syntax was checked, because {name} was not found next to this file"
                    );
                    (Pos::START, INFORMATION, message)
                }
            };
            return vec![diagnostic(text, pos, level, &message)];
        };
        let template_text = match &template.text {
            Ok(text) => text,
            Err(reason) => {
                let message = format!("cannot read the template `{}`: {reason}", template.name);
                return vec![diagnostic(text, Pos::START, ERROR, &message)];
            }
        };
        let config = self.read_imports(document);
        match sealconf::load_files(template_text, &config) {
            Ok(_) => Vec::new(),
            Err(errors) => errors
                .iter()
                .map(|error| self.config_diagnostic(uri, &config, &template, template_text, error))
                .collect(),
        }
    }

    /// Reads what a config imports, preferring what is open in the editor over what is
    /// saved.
    fn read_imports(&self, config: &Document) -> ConfigFiles {
        let Some(path) = &config.path else {
            return ConfigFiles::single(&config.text);
        };
        let path = path.canonicalize().unwrap_or_else(|_| path.clone());
        ConfigFiles::read(path, &config.text, |path| {
            let (path, bytes) = sealconf::read_import(path)?;
            let is_open = |document: &&Document| document.path.as_ref() == Some(&path);
            let open = self.documents.values().find(is_open);
            let bytes = open.map_or(bytes, |document| document.text.clone().into_bytes());
            Ok((path, bytes))
        })
    }

    fn config_diagnostic(
        &self,
        uri: &str,
        config: &ConfigFiles,
        template: &Template,
        template_text: &str,
        found: &Diagnostic,
    ) -> Value {
        let text = &config.files()[0].text;
        let name = |file: usize| file_name(&config.files()[file].path);
        let error = &found.error;
        // Where this file led to the mistake. For a mistake in an imported file, the
        // last note is the import that leads to it.
        let mut notes = found.notes.iter().filter(|note| note.file == 0);
        let here = match found.source {
            Source::Template => notes.next(),
            Source::Config(_) => notes.next_back(),
        };
        let here = here.map_or(Pos::START, |note| note.error.pos);
        let mut related = Vec::new();
        let mut places = Vec::new();
        let (pos, mut message) = match found.source {
            Source::Config(0) => (error.pos, error.message.clone()),
            // A mistake in an imported file: show it where this file imports it.
            Source::Config(file) => (here, format!("{}:{error}", name(file))),
            // A mistake in the template: show it where the config caused it.
            Source::Template => {
                related.push(json!({
                    "location": {
                        "uri": template.uri,
                        "range": range(template_text, error.pos),
                    },
                    "message": error.message,
                }));
                let message = format!("{}:{}: {}", template.name, error.pos, error.message);
                (here, message)
            }
        };
        for note in &found.notes {
            let (uri, text, place) = match note.file {
                0 => (uri.to_string(), text, String::new()),
                file => {
                    let imported = &config.files()[file];
                    let place = format!("{}:", name(file));
                    (path_to_uri(&imported.path), &imported.text, place)
                }
            };
            related.push(json!({
                "location": { "uri": uri, "range": range(text, note.error.pos) },
                "message": note.error.message,
            }));
            places.push(format!("\nnote: {place}{}", note.error));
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

    /// Finds the template with the same name in the same folder, or else the one
    /// from the settings.
    fn find_template(&self, config: &Document) -> Option<Template> {
        let own = config
            .path
            .as_ref()
            .map(|path| path.with_extension("slcft"));
        own.and_then(|path| self.read_template(&path, false))
            .or_else(|| self.read_template(self.default_template.as_deref()?, true))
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
