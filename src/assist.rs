//! Suggestions and descriptions for editors.
//!
//! A file is rarely valid while it is being edited, so this does not parse it. It
//! works out where the cursor is from the tokens before it, and looks up the names
//! there in the template's outline.

use crate::Pos;
use crate::ast::{ConfigStmt, ExprKind, Rest, Scalar, Segment as AstSegment};
use crate::builtins::{self, IMPORT};
use crate::files::ConfigFiles;
use crate::lexer::{Tok, Token, lex};
use crate::limit::Choice;
use crate::outline::{Outline, Shape, ShapeKind, Source, until_value_end};
use crate::parser::{is_reserved, quote, show_key};
use std::collections::HashSet;

/// The most nodes to compare when a path has key lists.
const MAX_NODES: usize = 100;

const TYPES: [&str; 12] = [
    "u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64", "bool", "string",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub name: String,
    /// The name as it must be written, with quotes if it needs them.
    pub text: String,
    pub kind: SuggestionKind,
    pub detail: String,
    /// The comment above its declaration.
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKind {
    Field,
    Object,
    Variable,
    Function,
    Keyword,
    /// One of the allowed values of a field.
    Value,
}

/// What the name at a position means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    pub start: Pos,
    pub end: Pos,
    /// Its declaration, as in a template.
    pub code: String,
    pub note: Option<&'static str>,
    /// The comment above the declaration.
    pub comment: Option<String>,
}

/// Where a name is declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Declaration {
    /// Whether it is in the template, rather than in the file with the name.
    pub in_template: bool,
    pub pos: Pos,
}

/// A local variable, a parameter or a function.
#[derive(Debug, Clone)]
pub(crate) struct Definition {
    pub name: String,
    pub is_function: bool,
    pub local: bool,
    pub code: String,
    pub pos: Pos,
    pub comment: Option<String>,
}

/// Where the contents of a file go: the path of the object that imports it. Empty for a
/// file that is not imported.
#[derive(Debug, Clone, Default)]
pub struct Mount(Vec<Segment>);

impl ConfigFiles {
    /// The first place that imports a file of this config.
    pub fn mount(&self, file: usize) -> Option<Mount> {
        if file == 0 {
            return Some(Mount::default());
        }
        let mut path = Vec::new();
        self.find_mount(0, file, &mut path, &mut HashSet::new())
            .then_some(Mount(path))
    }

    /// Looks in `from` and what it imports. If this finds the file, `path` leads to it.
    fn find_mount(
        &self,
        from: usize,
        file: usize,
        path: &mut Vec<Segment>,
        seen: &mut HashSet<usize>,
    ) -> bool {
        // Another import of the same file cannot lead to anything new.
        seen.insert(from) && self.find_in(&self.files()[from].stmts, from, file, path, seen)
    }

    fn find_in(
        &self,
        stmts: &[ConfigStmt],
        from: usize,
        file: usize,
        path: &mut Vec<Segment>,
        seen: &mut HashSet<usize>,
    ) -> bool {
        let length = path.len();
        for stmt in stmts {
            let (steps, bodies): (_, Vec<&[ConfigStmt]>) = match stmt {
                ConfigStmt::Import(import) => {
                    let target = self.files()[from].imports.get(&import.path);
                    if target.is_some_and(|&target| {
                        target == file || self.find_mount(target, file, path, seen)
                    }) {
                        return true;
                    }
                    continue;
                }
                ConfigStmt::Block { path, body } => (&path.segments, vec![body]),
                ConfigStmt::Assign { path, value } => match &value.kind {
                    ExprKind::Objects(items) => {
                        (&path.segments, items.iter().map(|i| &i.body[..]).collect())
                    }
                    _ => continue,
                },
                ConfigStmt::Local(_) | ConfigStmt::Function(_) => continue,
            };
            path.extend(steps.iter().map(|step| match step {
                AstSegment::Key(key) => Segment::Key(key.name.clone()),
                AstSegment::List(list) => Segment::List {
                    keys: list.keys.iter().map(|key| key.name.clone()).collect(),
                    star: false,
                },
            }));
            if matches!(stmt, ConfigStmt::Assign { .. }) {
                path.push(Segment::Item);
            }
            for body in bodies {
                if self.find_in(body, from, file, path, seen) {
                    return true;
                }
            }
            path.truncate(length);
        }
        false
    }
}

/// The path in an `import`, with its quotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPath {
    pub path: String,
    pub start: Pos,
    pub end: Pos,
}

/// Finds the imports in a config, even if it has mistakes.
pub fn import_paths(text: &str) -> Vec<ImportPath> {
    let tokens = lex_valid_part(text);
    let found = tokens.windows(3).filter_map(|tokens| match tokens {
        [import, paren, path] if is_word(import, IMPORT) && paren.tok == Tok::LParen => {
            let Tok::Str(name) = &path.tok else {
                return None;
            };
            Some(ImportPath {
                path: name.clone(),
                start: path.pos,
                end: path.end,
            })
        }
        _ => None,
    });
    found.collect()
}

/// If the position is in a string, returns the tokens before it and what has been typed
/// of it. Ignores strings with escapes.
fn unfinished_string(text: &str, pos: Pos) -> Option<(Vec<Token>, &str)> {
    let before = &text[..Source::new(text, &[]).offset(pos)];
    let quote = before.rfind('"')?;
    let typed = &before[quote + 1..];
    if typed.contains(['\n', '\\']) {
        return None;
    }
    let mut tokens = lex(&format!("{before}\"")).ok()?;
    // The end of the file, and the string. A quote in a comment does not start one.
    tokens.pop();
    let string = tokens.pop()?;
    let start = Source::new(text, &[]).offset(string.pos);
    (start == quote).then_some((tokens, typed))
}

/// What has been typed of the path of an `import`, if the position is in one.
pub fn unfinished_import(text: &str, pos: Pos) -> Option<&str> {
    let (tokens, typed) = unfinished_string(text, pos)?;
    let in_import = matches!(tokens.as_slice(), [.., import, paren]
        if is_word(import, IMPORT) && paren.tok == Tok::LParen);
    in_import.then_some(typed)
}

/// Suggests what to write in a string, if the position is in one that must have one of
/// some allowed values. Also returns what has been typed of it. The suggestions have no
/// quotes around them.
pub fn suggest_string<'t>(
    text: &'t str,
    pos: Pos,
    outline: &Outline,
    mount: &Mount,
) -> Option<(&'t str, Vec<Suggestion>)> {
    let (tokens, typed) = unfinished_string(text, pos)?;
    let all = lex_valid_part(text);
    let Place::Value {
        field,
        in_field: true,
        slot,
        ..
    } = place(&Source::new(text, &all), &tokens, mount)?
    else {
        return None;
    };
    let fields = find(&outline.root, &field);
    let mut out = Suggestions::default();
    for (choice, detail) in fields.first()?.choices(slot) {
        if let Choice::String(value) = choice {
            let quoted = quote(value);
            let text = quoted[1..quoted.len() - 1].to_string();
            out.add(value, text, SuggestionKind::Value, detail, None);
        }
    }
    (!out.list.is_empty()).then_some((typed, out.list))
}

/// One step of a path that is being written.
#[derive(Debug, Clone)]
enum Segment {
    Key(String),
    List {
        keys: Vec<String>,
        star: bool,
    },
    /// Any item of a list of objects.
    Item,
}

/// What belongs at a position.
enum Place {
    /// A key of the object at `path`.
    Key {
        path: Vec<Segment>,
        /// The other keys, if this is inside brackets.
        list: Option<Vec<String>>,
        /// Whether a statement starts here.
        first: bool,
        /// Whether a type comes before the path.
        typed: bool,
    },
    /// Part of a value.
    Value {
        /// The field being set. In locals and functions, the object that the file adds
        /// to instead.
        field: Vec<Segment>,
        in_field: bool,
        /// Whether the value starts with `[`.
        is_list: bool,
        slot: Slot,
        /// The keys before this one, as in `a.b.`.
        before: Vec<String>,
        /// The parameters and variables of the function around it.
        names: Vec<Definition>,
    },
    /// An item of a list of objects.
    Item,
    Type,
    /// The start of a statement in a function.
    Body,
}

/// What can be written at a place in a value, going by what is before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Whole,
    /// A whole item of a list.
    Item,
    /// Only a part of a calculation.
    Part,
}

enum Frame {
    Block(Vec<Segment>),
    /// A list of objects at this path.
    List(Vec<Segment>),
    Function(Vec<Definition>),
    Unknown,
}

/// Suggests what to write at a position in a template or config. `outline`
/// describes the template, if it is known. `mount` is where the file's contents go.
pub fn suggest(
    text: &str,
    pos: Pos,
    is_template: bool,
    outline: Option<&Outline>,
    mount: &Mount,
) -> Vec<Suggestion> {
    let end = Source::new(text, &[]).offset(pos);
    // The extra token disappears if the cursor is in a comment, and causes an
    // error if it is in a string.
    let Ok(mut tokens) = lex(&format!("{};", &text[..end])) else {
        return Vec::new();
    };
    tokens.pop();
    if tokens.pop().is_none_or(|token| token.pos != pos) {
        return Vec::new();
    }
    // Leave out what has been typed of the name so far.
    match tokens.last() {
        Some(Token { tok, end, .. }) if *end == pos => match tok {
            Tok::Ident(_) => {
                tokens.pop();
            }
            Tok::Int(_) | Tok::Float { .. } | Tok::Str(_) | Tok::CurrentKey => return Vec::new(),
            _ => {}
        },
        _ => {}
    }

    let all = lex_valid_part(text);
    let source = Source::new(text, &all);
    let Some(place) = place(&source, &tokens, mount) else {
        return Vec::new();
    };
    let mut out = Suggestions::default();
    match place {
        Place::Item if !is_template => out.definition(import()),
        Place::Item => {}
        Place::Type => out.types(),
        Place::Body => {
            out.keyword("return");
            out.types();
        }
        Place::Key {
            path,
            list,
            first,
            typed,
        } => {
            // After a type comes a new name, unless it is inside another object.
            if !(first && typed) {
                let nodes = outline.map_or(Vec::new(), |o| find(&o.root, &path));
                if let Some(node) = nodes.first()
                    && (list.is_none() || node.is_collection())
                {
                    let used = list.unwrap_or_default();
                    let children = node.children().iter();
                    children
                        .filter(|child| !used.contains(&child.name))
                        .for_each(|child| out.shape(child));
                }
            }
            if first && !typed && path.len() == mount.0.len() {
                out.keyword("local");
            }
            if first && !is_template {
                out.definition(import());
            }
            if first && !typed && is_template {
                out.keyword("obj");
                out.types();
                out.keyword("any");
            }
        }
        Place::Value {
            field,
            in_field,
            is_list,
            slot,
            before,
            names,
        } => {
            let object = object_of(&field, in_field);
            let root = outline.map(|outline| &outline.root);
            if !before.is_empty() {
                let nodes = root.and_then(|root| resolve(root, object, &before));
                if let Some(node) = nodes.unwrap_or_default().first() {
                    node.children().iter().for_each(|child| out.shape(child));
                }
                return out.list;
            }
            let target = match root {
                Some(root) if in_field => find(root, &field),
                _ => Vec::new(),
            };
            let is_object = |node: &&Shape| matches!(node.kind, ShapeKind::Object { .. });
            let items = target.first().is_some_and(|node| node.item().is_some());
            if items || target.first().is_some_and(is_object) {
                // Only blocks fit here, in a list or not.
                if items == is_list && !is_template {
                    out.definition(import());
                }
                return out.list;
            }
            let ty = match target.first().map(|node| &node.kind) {
                Some(ShapeKind::Value { ty, .. }) => Some(*ty),
                Some(_) => None,
                None => root
                    .filter(|_| in_field && !is_template)
                    .and_then(|root| find_rest(root, &field))
                    .map(|found| found.rest.ty),
            };
            for (choice, detail) in target.first().iter().flat_map(|node| node.choices(slot)) {
                let text = choice.to_string();
                out.add(&text, text.clone(), SuggestionKind::Value, detail, None);
            }
            if ty.is_none_or(|ty| matches!(ty.scalar, Scalar::Bool | Scalar::Any)) {
                out.keyword("true");
                out.keyword("false");
            }
            for definition in names.into_iter().chain(definitions(&source, is_template)) {
                out.definition(definition);
            }
            for function in outline.iter().flat_map(|outline| &outline.functions) {
                out.definition(function.clone());
            }
            builtins::all().for_each(|function| out.definition(function.into()));
            if let Some(root) = root {
                for object in enclosing(root, object) {
                    let children = object.children().iter();
                    children
                        // A template cannot calculate with a value of any type.
                        .filter(|child| !(is_template && child.is_any()))
                        .for_each(|child| out.shape(child));
                }
            }
            let in_collection = |root| {
                (0..field.len()).any(|n| {
                    in_field
                        && find(root, &field[..n])
                            .first()
                            .is_some_and(|n| n.is_collection())
                })
            };
            if root.is_some_and(in_collection) {
                out.keyword("$key");
            }
        }
    }
    out.list
}

/// What a name in a file refers to.
struct Name<'o> {
    start: Pos,
    end: Pos,
    meaning: Meaning<'o>,
}

enum Meaning<'o> {
    Definition {
        definition: Definition,
        in_template: bool,
    },
    BuiltIn(Definition),
    /// Never empty. There are several if the path has key lists.
    Nodes {
        path: String,
        nodes: Vec<&'o Shape>,
    },
    /// A field that the template accepts without declaring it.
    Undeclared {
        /// The object that accepts it.
        path: String,
        rest: Rest,
        pos: Pos,
    },
}

fn identify<'o>(
    text: &str,
    pos: Pos,
    is_template: bool,
    outline: Option<&'o Outline>,
    mount: &Mount,
) -> Option<Name<'o>> {
    let tokens = lex_valid_part(text);
    let source = Source::new(text, &tokens);
    let index = tokens.iter().position(|token| {
        token.pos <= pos && pos <= token.end && matches!(token.tok, Tok::Ident(_) | Tok::Str(_))
    })?;
    let token = &tokens[index];
    let name = match &token.tok {
        Tok::Ident(name) if !is_reserved(name) => name,
        Tok::Str(name) => name,
        _ => return None,
    };
    let answer = |meaning| {
        Some(Name {
            start: token.pos,
            end: token.end,
            meaning,
        })
    };
    let next = tokens.get(index + 1);
    let called = next.is_some_and(|next| next.tok == Tok::LParen);
    if called && name == IMPORT && !is_template {
        return answer(Meaning::BuiltIn(import()));
    }
    let defined = |names: Vec<Definition>| {
        let own = names.into_iter().chain(definitions(&source, is_template));
        let shared = outline.iter().flat_map(|outline| &outline.functions);
        own.map(|definition| (definition, is_template))
            .chain(shared.map(|function| (function.clone(), true)))
            .find(|(found, _)| found.name == *name && found.is_function == called)
            .map(|(definition, in_template)| Meaning::Definition {
                definition,
                in_template,
            })
            .or_else(|| {
                let function = builtins::find(name).filter(|_| called)?;
                Some(Meaning::BuiltIn(function.into()))
            })
    };
    let root = outline.map(|outline| &outline.root);

    let (path, nodes) = match place(&source, &tokens[..index], mount)? {
        Place::Key { .. } if called => return answer(defined(Vec::new())?),
        Place::Key { mut path, .. } => {
            path.push(Segment::Key(name.clone()));
            let nodes = find(root?, &path);
            if nodes.is_empty() && !is_template {
                let found = find_rest(root?, &path)?;
                return answer(Meaning::Undeclared {
                    path: show_from_item(&path[..found.depth]),
                    rest: found.rest,
                    pos: found.pos,
                });
            }
            (path, nodes)
        }
        Place::Value {
            field,
            in_field,
            mut before,
            names,
            ..
        } => {
            if before.is_empty() {
                // A string in a value is only a string.
                if matches!(token.tok, Tok::Str(_)) {
                    return None;
                }
                if let Some(definition) = defined(names) {
                    return answer(definition);
                }
            }
            before.push(name.clone());
            let nodes = resolve(root?, object_of(&field, in_field), &before)?;
            (before.into_iter().map(Segment::Key).collect(), nodes)
        }
        Place::Item | Place::Type | Place::Body => return None,
    };
    if nodes.is_empty() {
        return None;
    }
    let path = show_from_item(&path);
    answer(Meaning::Nodes { path, nodes })
}

/// Shows a path. Within a list of objects, declarations start from the item.
fn show_from_item(path: &[Segment]) -> String {
    let item = path.iter().rposition(|part| matches!(part, Segment::Item));
    let path = &path[item.map_or(0, |index| index + 1)..];
    let path: Vec<String> = path.iter().map(Segment::show).collect();
    path.join(".")
}

/// Describes the name at a position.
pub fn describe(
    text: &str,
    pos: Pos,
    is_template: bool,
    outline: Option<&Outline>,
    mount: &Mount,
) -> Option<Description> {
    let name = identify(text, pos, is_template, outline, mount)?;
    let (code, note, comment) = match name.meaning {
        Meaning::Definition { definition, .. } | Meaning::BuiltIn(definition) => {
            (definition.code, None, definition.comment)
        }
        Meaning::Undeclared { path, rest, .. } => {
            let dot = if path.is_empty() { "" } else { "." };
            let code = format!("{} {path}{dot}{}", rest.ty, rest.brackets());
            (code, Some("The template does not declare this name."), None)
        }
        Meaning::Nodes { path, nodes } => {
            let node = nodes.first()?;
            // With several keys, only show what they have in common.
            let same = nodes.iter().all(|other| other.detail() == node.detail());
            let (code, note) = match &node.kind {
                ShapeKind::Object { .. } => {
                    let dot = if node.is_collection() { "." } else { "" };
                    let note = node.accepted().map(|_| "Accepts other fields too.");
                    (format!("obj {path}{dot}{}", node.key_set()), note)
                }
                ShapeKind::Value { .. } | ShapeKind::List { .. } if !same => {
                    let note = "The default depends on the key.";
                    (format!("{} {path}", node.type_name()), Some(note))
                }
                ShapeKind::Value { .. } | ShapeKind::List { .. } => {
                    let note = if node.has_default() {
                        None
                    } else if node.is_optional() {
                        Some("Optional: left out if it is not set.")
                    } else {
                        Some("Required: it has no default.")
                    };
                    (format!("{} {path}{}", node.type_name(), node.rest()), note)
                }
            };
            (code, note, node.comment.clone())
        }
    };
    Some(Description {
        start: name.start,
        end: name.end,
        code,
        note,
        comment,
    })
}

/// Finds where the name at a position is declared. There can be several places if
/// it is in a path with key lists.
pub fn declarations(
    text: &str,
    pos: Pos,
    is_template: bool,
    outline: Option<&Outline>,
    mount: &Mount,
) -> Vec<Declaration> {
    match identify(text, pos, is_template, outline, mount).map(|name| name.meaning) {
        None | Some(Meaning::BuiltIn(_)) => Vec::new(),
        Some(Meaning::Undeclared { pos, .. }) => vec![Declaration {
            in_template: true,
            pos,
        }],
        Some(Meaning::Definition {
            definition,
            in_template,
        }) => vec![Declaration {
            in_template,
            pos: definition.pos,
        }],
        Some(Meaning::Nodes { nodes, .. }) => {
            let mut places: Vec<Pos> = nodes.iter().map(|node| node.pos).collect();
            places.sort();
            places.dedup();
            let place = |pos| Declaration {
                in_template: true,
                pos,
            };
            places.into_iter().map(place).collect()
        }
    }
}

impl Shape {
    fn children(&self) -> &[Shape] {
        match &self.kind {
            ShapeKind::Object { children, .. } => children,
            ShapeKind::List { .. } | ShapeKind::Value { .. } => &[],
        }
    }

    /// What it accepts besides its declared fields, if it is an object.
    fn accepted(&self) -> Option<(Rest, Pos)> {
        match &self.kind {
            ShapeKind::Object { rest, .. } => *rest,
            ShapeKind::List { .. } | ShapeKind::Value { .. } => None,
        }
    }

    fn is_any(&self) -> bool {
        matches!(&self.kind, ShapeKind::Value { ty, .. } if ty.is_any())
    }

    fn is_collection(&self) -> bool {
        let ShapeKind::Object { collection, .. } = &self.kind else {
            return false;
        };
        *collection
    }

    /// Finds a child. In an open collection, every key has one.
    fn child(&self, name: &str) -> Option<&Shape> {
        let children = self.children();
        let find = |name: &str| children.iter().find(|child| child.name == name);
        find(name).or_else(|| find(""))
    }

    /// The keys of a collection, as in its declaration.
    fn key_set(&self) -> String {
        if !self.is_collection() {
            return String::new();
        }
        let show = |child: &Shape| match child.name.as_str() {
            "" => "*".to_string(),
            name => show_key(name),
        };
        let keys: Vec<String> = self.children().iter().map(show).collect();
        format!("[{}]", keys.join(", "))
    }

    /// What every item contains, if this is a list of objects.
    fn item(&self) -> Option<&Shape> {
        match &self.kind {
            ShapeKind::List { item, .. } => Some(item),
            _ => None,
        }
    }

    fn is_optional(&self) -> bool {
        matches!(
            self.kind,
            ShapeKind::Value { optional: true, .. } | ShapeKind::List { optional: true, .. }
        )
    }

    fn has_default(&self) -> bool {
        match &self.kind {
            ShapeKind::Object { .. } => false,
            ShapeKind::List { default, .. } => default.is_some(),
            ShapeKind::Value { default, .. } => default.is_some(),
        }
    }

    /// The allowed values that fit at a place in this field's value, with a remark.
    fn choices(&self, slot: Slot) -> Vec<(&Choice, String)> {
        let ShapeKind::Value {
            ty,
            default,
            limit: Some(limit),
            ..
        } = &self.kind
        else {
            return Vec::new();
        };
        if slot != if ty.list { Slot::Item } else { Slot::Whole } {
            return Vec::new();
        }
        let remark = |choice: &Choice| match default {
            Some(default) if *default == choice.to_string() => "default".to_string(),
            _ => String::new(),
        };
        let choices = limit.choices().iter();
        choices.map(|choice| (choice, remark(choice))).collect()
    }

    /// A field's type, as in its declaration.
    fn type_name(&self) -> String {
        let mark = if self.is_optional() { "?" } else { "" };
        match &self.kind {
            ShapeKind::Object { .. } => "obj".to_string(),
            ShapeKind::List { .. } => format!("obj[]{mark}"),
            ShapeKind::Value { ty, .. } => format!("{ty}{mark}"),
        }
    }

    /// The part of a field's declaration after its name.
    fn rest(&self) -> String {
        let (default, limit) = match &self.kind {
            ShapeKind::Object { .. } => return String::new(),
            ShapeKind::List { default, .. } => (*default, &None),
            ShapeKind::Value { default, limit, .. } => (default.as_deref(), limit),
        };
        let default = default.map(|text| format!(" = {text}"));
        let limit = limit.as_ref().map(|limit| format!(" {limit}"));
        default.unwrap_or_default() + &limit.unwrap_or_default()
    }

    fn detail(&self) -> String {
        match &self.kind {
            ShapeKind::Object { .. } => format!("obj {}", self.key_set()).trim_end().to_string(),
            ShapeKind::Value { .. } | ShapeKind::List { .. } => {
                let required = !self.has_default() && !self.is_optional();
                let required = if required { " (required)" } else { "" };
                format!("{}{}{required}", self.type_name(), self.rest())
            }
        }
    }
}

impl Segment {
    fn show(&self) -> String {
        match self {
            Segment::Key(key) => show_key(key),
            Segment::Item => "*".to_string(),
            Segment::List { keys, star } => {
                let mut keys: Vec<String> = keys.iter().map(|key| show_key(key)).collect();
                if *star {
                    keys.push("*".to_string());
                }
                format!("[{}]", keys.join(", "))
            }
        }
    }
}

/// Everything that a path refers to: more than one node if it has key lists.
fn find<'s>(root: &'s Shape, path: &[Segment]) -> Vec<&'s Shape> {
    let mut nodes = vec![root];
    for segment in path {
        let mut next: Vec<&Shape> = Vec::new();
        for node in nodes {
            match segment {
                Segment::Key(key) => next.extend(node.child(key)),
                Segment::Item => next.extend(node.item()),
                Segment::List { star: true, .. } => next.extend(node.children()),
                Segment::List { keys, .. } => {
                    next.extend(keys.iter().filter_map(|key| node.child(key)));
                }
            }
            next.truncate(MAX_NODES);
        }
        nodes = next;
    }
    nodes
}

/// Why the template accepts a field that it does not declare.
struct FoundRest {
    /// How many steps lead to the object that accepts it.
    depth: usize,
    rest: Rest,
    pos: Pos,
}

/// Finds the object that accepts the undeclared field at a path, if there is one.
fn find_rest(root: &Shape, path: &[Segment]) -> Option<FoundRest> {
    // The last object that exists. An undeclared field starts after it.
    let (depth, nodes) = (0..path.len())
        .rev()
        .map(|depth| (depth, find(root, &path[..depth])))
        .find(|(_, nodes)| !nodes.is_empty())?;
    let (rest, pos) = nodes.iter().find_map(|node| node.accepted())?;
    let steps = &path[depth..];
    let keys = steps.iter().all(|step| matches!(step, Segment::Key(_)));
    (keys && (rest.deep || steps.len() == 1)).then_some(FoundRest { depth, rest, pos })
}

/// The object in which a value starts to look for names.
fn object_of(field: &[Segment], in_field: bool) -> &[Segment] {
    &field[..field.len() - usize::from(in_field)]
}

/// The objects whose fields a value can name directly, from `object` outwards.
/// Collections are left out, because their keys must not capture names.
fn enclosing<'s>(root: &'s Shape, object: &[Segment]) -> Vec<&'s Shape> {
    let parents = (0..=object.len()).rev();
    parents
        .filter_map(|length| find(root, &object[..length]).first().copied())
        .filter(|node| !node.is_collection())
        .collect()
}

/// Finds what `keys` refers to in a value in an object.
fn resolve<'s>(root: &'s Shape, object: &[Segment], keys: &[String]) -> Option<Vec<&'s Shape>> {
    let first = enclosing(root, object)
        .into_iter()
        .find_map(|object| object.child(&keys[0]))?;
    let rest: Vec<Segment> = keys[1..].iter().cloned().map(Segment::Key).collect();
    Some(find(first, &rest))
}

/// The tokens up to the first one that is not valid.
fn lex_valid_part(text: &str) -> Vec<Token> {
    lex(text)
        .or_else(|error| lex(&text[..Source::new(text, &[]).offset(error.pos)]))
        .unwrap_or_default()
}

/// Works out what belongs after some tokens. Returns `None` if nothing does, or if
/// it is not clear.
fn place(source: &Source, tokens: &[Token], mount: &Mount) -> Option<Place> {
    let mut frames = vec![Frame::Block(mount.0.clone())];
    let mut start = 0;
    for (index, token) in tokens.iter().enumerate() {
        let statement = &tokens[start..index];
        match token.tok {
            Tok::RBracket if matches!(frames.last(), Some(Frame::List(_))) => {
                // The end of a list of objects. What follows ends its statement.
                frames.pop();
                start = index;
                continue;
            }
            Tok::Semi => {
                if let Some(Frame::Function(names)) = frames.last_mut() {
                    names.extend(definition(source, statement));
                }
            }
            Tok::LBrace => {
                if let Some(path) = objects_start(frames.last()?, statement) {
                    frames.push(Frame::List(path));
                }
                let frame = open(source, frames.last()?, statement);
                frames.push(frame);
            }
            Tok::RBrace => {
                frames.pop();
            }
            _ => continue,
        }
        start = index + 1;
    }

    let statement = &tokens[start..];
    let prefix = match frames.pop()? {
        Frame::Block(prefix) => prefix,
        Frame::Function(names) => {
            let value = match statement.first() {
                None => return Some(Place::Body),
                Some(first) if is_word(first, "return") => &statement[1..],
                Some(_) => after_eq(statement)?,
            };
            return value_place(value, mount.0.clone(), false, names);
        }
        Frame::List(_) => {
            let after_comma = statement.last().is_some_and(|last| last.tok == Tok::Comma);
            return after_comma.then_some(Place::Item);
        }
        Frame::Unknown => return None,
    };
    let is_local = statement
        .first()
        .is_some_and(|first| is_word(first, "local"));
    if is_local {
        return match after_eq(statement) {
            Some(value) => value_place(value, mount.0.clone(), false, Vec::new()),
            None if statement.len() == 1 => Some(Place::Type),
            None => None,
        };
    }
    let rest = without_type(statement);
    let typed = rest.len() < statement.len();
    if let Some(value) = after_eq(rest) {
        let path = rest.len() - value.len() - 1;
        let (path, PathEnd::Key) = read_path(&rest[..path])? else {
            return None;
        };
        return value_place(value, [prefix, path].concat(), true, Vec::new());
    }
    let (path, end) = read_path(rest)?;
    let list = match end {
        PathEnd::Key => return None,
        PathEnd::Dot => None,
        PathEnd::List(keys) => Some(keys),
    };
    Some(Place::Key {
        first: rest.is_empty(),
        path: [prefix, path].concat(),
        list,
        typed,
    })
}

/// The path of the list of objects that starts here, if `{` comes after `a.b = [`.
/// There can be imports in between.
fn objects_start(outer: &Frame, statement: &[Token]) -> Option<Vec<Segment>> {
    let Frame::Block(prefix) = outer else {
        return None;
    };
    let [bracket, items @ ..] = after_eq(statement)? else {
        return None;
    };
    let imports = |token: &Token| {
        is_word(token, IMPORT)
            || matches!(
                token.tok,
                Tok::LParen | Tok::Str(_) | Tok::RParen | Tok::Comma
            )
    };
    if bracket.tok != Tok::LBracket || !items.iter().all(imports) {
        return None;
    }
    let path = &statement[..statement.len() - items.len() - 2];
    match read_path(path)? {
        (path, PathEnd::Key) => Some([prefix.clone(), path].concat()),
        _ => None,
    }
}

/// What a `{` after a statement opens.
fn open(source: &Source, outer: &Frame, statement: &[Token]) -> Frame {
    let prefix = match outer {
        Frame::Block(prefix) => prefix,
        Frame::List(path) => return Frame::Block([path.as_slice(), &[Segment::Item]].concat()),
        Frame::Function(_) | Frame::Unknown => return Frame::Unknown,
    };
    if let Some(parens) = statement.iter().position(|t| t.tok == Tok::LParen) {
        let parameters = statement[parens + 1..].split(|t| t.tok == Tok::Comma);
        return Frame::Function(
            parameters
                .filter_map(|tokens| {
                    let rest = without_type(tokens);
                    let Tok::Ident(name) = &rest.first()?.tok else {
                        return None;
                    };
                    let end = tokens.len() - rest.len() + 1;
                    (end > 1).then(|| Definition {
                        name: name.clone(),
                        is_function: false,
                        local: true,
                        code: source.slice(&tokens[..end]),
                        pos: rest[0].pos,
                        comment: None,
                    })
                })
                .collect(),
        );
    }
    let is_list = matches!(statement, [first, bracket, ..]
        if is_word(first, "obj") && bracket.tok == Tok::LBracket);
    let path = without_type(statement);
    let path = match path.split_last() {
        Some((last, path)) if last.tok == Tok::Eq => path,
        _ => path,
    };
    match read_path(path) {
        Some((path, PathEnd::Key)) => {
            let item: &[Segment] = if is_list { &[Segment::Item] } else { &[] };
            Frame::Block([prefix, path.as_slice(), item].concat())
        }
        _ => Frame::Unknown,
    }
}

/// What the last token of an unfinished path is.
enum PathEnd {
    Key,
    /// A dot, or nothing at all: a key must follow.
    Dot,
    /// An open bracket with some keys, where another key must follow.
    List(Vec<String>),
}

fn read_path(tokens: &[Token]) -> Option<(Vec<Segment>, PathEnd)> {
    let mut path = Vec::new();
    let mut rest = tokens.iter().map(|token| &token.tok);
    loop {
        match rest.next() {
            None => return Some((path, PathEnd::Dot)),
            Some(Tok::Ident(key) | Tok::Str(key)) => path.push(Segment::Key(key.clone())),
            Some(Tok::LBracket) => {
                let (mut keys, mut star) = (Vec::new(), false);
                loop {
                    match rest.next() {
                        None => return Some((path, PathEnd::List(keys))),
                        Some(Tok::Ident(key) | Tok::Str(key)) => keys.push(key.clone()),
                        Some(Tok::Star) => star = true,
                        _ => return None,
                    }
                    match rest.next()? {
                        Tok::Comma => {}
                        Tok::RBracket => break,
                        _ => return None,
                    }
                }
                path.push(Segment::List { keys, star });
            }
            Some(_) => return None,
        }
        match rest.next() {
            None => return Some((path, PathEnd::Key)),
            Some(Tok::Dot) => {}
            Some(_) => return None,
        }
    }
}

/// The place at the end of an unfinished value.
fn value_place(
    value: &[Token],
    field: Vec<Segment>,
    in_field: bool,
    names: Vec<Definition>,
) -> Option<Place> {
    if let [.., import, paren] = value
        && is_word(import, IMPORT)
        && paren.tok == Tok::LParen
    {
        // Only a path in quotes fits here.
        return None;
    }
    if until_value_end(value).len() < value.len() {
        // In the limit after `in`.
        return None;
    }
    let is_list = value.first().is_some_and(|t| t.tok == Tok::LBracket);
    let slot = match value {
        [] => Slot::Whole,
        [_] if is_list => Slot::Item,
        [_, items @ .., last] if is_list && last.tok == Tok::Comma && is_closed(items) => {
            Slot::Item
        }
        _ => Slot::Part,
    };
    let mut before = Vec::new();
    let mut rest = value;
    while let [start @ .., key, dot] = rest
        && dot.tok == Tok::Dot
    {
        match &key.tok {
            Tok::Ident(name) => before.push(name.clone()),
            Tok::Str(name) => before.push(name.clone()),
            _ => return None,
        }
        rest = start;
    }
    let after_operator = rest.last().is_none_or(|last| {
        matches!(
            last.tok,
            Tok::Plus
                | Tok::Minus
                | Tok::Star
                | Tok::Slash
                | Tok::LParen
                | Tok::LBracket
                | Tok::Comma
        )
    });
    before.reverse();
    after_operator.then_some(Place::Value {
        field,
        in_field,
        is_list,
        slot,
        before,
        names,
    })
}

/// Whether every bracket and parenthesis that these tokens open is closed again.
fn is_closed(tokens: &[Token]) -> bool {
    let depth = |depth: usize, token: &Token| match token.tok {
        Tok::LParen | Tok::LBracket => Some(depth + 1),
        Tok::RParen | Tok::RBracket => depth.checked_sub(1),
        _ => Some(depth),
    };
    tokens.iter().try_fold(0, depth) == Some(0)
}

fn is_word(token: &Token, word: &str) -> bool {
    matches!(&token.tok, Tok::Ident(name) if name == word)
}

fn after_eq(statement: &[Token]) -> Option<&[Token]> {
    let eq = statement.iter().position(|token| token.tok == Tok::Eq)?;
    Some(&statement[eq + 1..])
}

/// Removes a type from the start, if there is one.
fn without_type(tokens: &[Token]) -> &[Token] {
    let rest = match tokens {
        // `any` is also a name, so it is only a type if something follows that a name
        // cannot have after it.
        [first, next, ..]
            if is_word(first, "any")
                && matches!(
                    next.tok,
                    Tok::Ident(_) | Tok::Str(_) | Tok::LBracket | Tok::Question
                ) =>
        {
            &tokens[1..]
        }
        [first, rest @ ..]
            if is_word(first, "obj") || TYPES.iter().any(|ty| is_word(first, ty)) =>
        {
            rest
        }
        _ => return tokens,
    };
    let rest = match rest {
        [open, close, rest @ ..] if open.tok == Tok::LBracket && close.tok == Tok::RBracket => rest,
        _ => rest,
    };
    match rest {
        [mark, rest @ ..] if mark.tok == Tok::Question => rest,
        _ => rest,
    }
}

/// Reads the start of a statement as a definition: a variable or a function.
fn definition(source: &Source, statement: &[Token]) -> Option<Definition> {
    let local = is_word(statement.first()?, "local");
    let typed = &statement[usize::from(local)..];
    let rest = without_type(typed);
    let [name, after, ..] = rest else {
        return None;
    };
    let Tok::Ident(text) = &name.tok else {
        return None;
    };
    if rest.len() == typed.len() {
        return None;
    }
    let is_function = after.tok == Tok::LParen;
    let end = match after.tok {
        Tok::LParen => 1 + statement.iter().position(|t| t.tok == Tok::RParen)?,
        Tok::Eq => {
            let value = after_eq(statement)?;
            statement.len() - value.len() + until_value_end(value).len()
        }
        _ => return None,
    };
    Some(Definition {
        name: text.clone(),
        is_function,
        local,
        code: source.slice(&statement[..end]),
        pos: name.pos,
        comment: source.comment_above(statement[0].pos),
    })
}

/// The locals and functions of a file. In a template, a variable without `local`
/// is a field.
pub(crate) fn definitions(source: &Source, is_template: bool) -> Vec<Definition> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, token) in source.tokens.iter().enumerate() {
        match token.tok {
            Tok::Semi | Tok::LBrace | Tok::Eof if depth == 0 => {
                found.extend(definition(source, &source.tokens[start..index]));
            }
            Tok::Semi | Tok::LBrace | Tok::RBrace => {}
            _ => continue,
        }
        match token.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => depth = depth.saturating_sub(1),
            _ => {}
        }
        start = index + 1;
    }
    found.retain(|found| found.local || (found.is_function && is_template));
    found
}

impl From<&builtins::Builtin> for Definition {
    fn from(function: &builtins::Builtin) -> Self {
        let params = function.params.iter();
        let params: Vec<String> = params.map(|(name, ty)| format!("{ty} {name}")).collect();
        let (name, result) = (function.name, function.result);
        built_in(
            name,
            format!("{result} {name}({})", params.join(", ")),
            function.description,
        )
    }
}

/// Describes `import`, which is not an ordinary function.
fn import() -> Definition {
    let description = "Adds the contents of another config here. The path starts with `./` or \
                       `../`, and is relative to this file.";
    built_in(IMPORT, format!("{IMPORT}(\"./other.slcf\")"), description)
}

fn built_in(name: &str, code: String, description: &str) -> Definition {
    Definition {
        name: name.to_string(),
        is_function: true,
        local: false,
        code,
        pos: Pos::START,
        comment: Some(description.to_string()),
    }
}

/// Suggestions, without repeats: the first with a name hides the others.
#[derive(Default)]
struct Suggestions {
    list: Vec<Suggestion>,
    seen: HashSet<(String, bool)>,
}

impl Suggestions {
    fn add(
        &mut self,
        name: &str,
        text: String,
        kind: SuggestionKind,
        detail: String,
        comment: Option<String>,
    ) {
        let is_function = kind == SuggestionKind::Function;
        if self.seen.insert((name.to_string(), is_function)) {
            self.list.push(Suggestion {
                name: name.to_string(),
                text,
                kind,
                detail,
                comment,
            });
        }
    }

    fn keyword(&mut self, word: &str) {
        let kind = SuggestionKind::Keyword;
        self.add(word, word.to_string(), kind, String::new(), None);
    }

    fn types(&mut self) {
        TYPES.iter().for_each(|ty| self.keyword(ty));
    }

    fn definition(&mut self, definition: Definition) {
        let kind = match definition.is_function {
            true => SuggestionKind::Function,
            false => SuggestionKind::Variable,
        };
        let name = definition.name;
        self.add(
            &name,
            name.clone(),
            kind,
            definition.code,
            definition.comment,
        );
    }

    fn shape(&mut self, shape: &Shape) {
        let kind = match shape.kind {
            ShapeKind::Object { .. } => SuggestionKind::Object,
            ShapeKind::List { .. } | ShapeKind::Value { .. } => SuggestionKind::Field,
        };
        if !shape.name.is_empty() {
            self.add(
                &shape.name,
                show_key(&shape.name),
                kind,
                shape.detail(),
                shape.comment.clone(),
            );
        }
    }
}
