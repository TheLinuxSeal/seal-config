use crate::ast::*;
use crate::builtins::IMPORT;
use crate::lexer::{Tok, Token, is_ident, lex};
use crate::{Error, Pos, Result};
use std::collections::HashSet;

/// How deeply braces, brackets and parentheses may nest. This keeps recursive
/// code from overflowing the stack on hostile input.
pub const MAX_NESTING: usize = 128;

pub fn parse_template(src: &str) -> Result<Vec<TemplateStmt>> {
    let mut parser = Parser::new(src, true)?;
    let mut stmts = Vec::new();
    while !parser.at(&Tok::Eof) {
        stmts.push(parser.template_stmt(true)?);
    }
    Ok(stmts)
}

pub fn parse_config(src: &str) -> Result<Vec<ConfigStmt>> {
    let mut parser = Parser::new(src, false)?;
    let mut stmts = Vec::new();
    while !parser.at(&Tok::Eof) {
        stmts.push(parser.config_stmt(true)?);
    }
    Ok(stmts)
}

/// One step of the path to a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part<'a> {
    /// Empty for any key without rules of its own; see `tree`.
    Key(&'a str),
    /// An item of a list of objects, counted from 0. `None` for any item.
    Item(Option<usize>),
}

/// Writes a path for messages, in the form that readers use.
pub(crate) fn show_path(path: &[Part]) -> String {
    let parts: Vec<String> = path
        .iter()
        .map(|part| match part {
            Part::Key("") | Part::Item(None) => "*".to_string(),
            Part::Key(key) => show_key(key),
            Part::Item(Some(index)) => index.to_string(),
        })
        .collect();
    parts.join(".")
}

/// Writes a key, quoted only if necessary.
pub(crate) fn show_key(key: &str) -> String {
    if is_ident(key) && !is_reserved(key) {
        key.to_string()
    } else {
        quote(key)
    }
}

pub(crate) fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn is_reserved(name: &str) -> bool {
    matches!(name, "local" | "obj" | "in" | "return" | "true" | "false")
        || Scalar::from_name(name).is_some()
}

/// Which brackets a path may contain.
#[derive(Clone, Copy, PartialEq)]
enum PathKind {
    /// A typed template path. Its last segment may be `[a, *]`.
    Declaration,
    /// Any other template path: `[a, b]` or `[*]`.
    Selector,
    /// A config path: `[a, b]` only.
    Config,
}

/// What follows the word `local`.
enum Definition {
    Local(Local),
    Function(Function),
}

struct Parser {
    tokens: Vec<Token>,
    /// Index of the current token; never moves past the final `Eof`.
    index: usize,
    depth: usize,
    is_template: bool,
}

impl Parser {
    fn new(src: &str, is_template: bool) -> Result<Self> {
        Ok(Parser {
            tokens: lex(src)?,
            index: 0,
            depth: 0,
            is_template,
        })
    }

    // Token helpers

    fn tok(&self) -> &Tok {
        &self.tokens[self.index].tok
    }

    fn pos(&self) -> Pos {
        self.tokens[self.index].pos
    }

    /// The token after the current one.
    fn next(&self) -> Option<&Tok> {
        self.token(1)
    }

    fn token(&self, ahead: usize) -> Option<&Tok> {
        self.tokens.get(self.index + ahead).map(|token| &token.tok)
    }

    fn at(&self, tok: &Tok) -> bool {
        self.tok() == tok
    }

    fn at_word(&self, word: &str) -> bool {
        matches!(self.tok(), Tok::Ident(name) if name == word)
    }

    fn at_import(&self) -> bool {
        self.at_word(IMPORT) && self.next() == Some(&Tok::LParen)
    }

    fn advance(&mut self) {
        if self.index + 1 < self.tokens.len() {
            self.index += 1;
        }
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        let found = self.at(tok);
        if found {
            self.advance();
        }
        found
    }

    fn unexpected<T>(&self, expected: &str) -> Result<T> {
        let message = format!("expected {expected}, found {}", self.tok());
        Err(Error::new(self.pos(), message))
    }

    /// Runs `inner` one nesting level deeper.
    fn nested<T>(&mut self, pos: Pos, inner: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth == MAX_NESTING {
            let message = format!("nested more than {MAX_NESTING} levels deep");
            return Err(Error::new(pos, message));
        }
        self.depth += 1;
        let result = inner(self);
        self.depth -= 1;
        result
    }

    // Parts shared by templates and configs

    /// Ends a statement: `;`, or nothing before `}` or the end of the file.
    fn end(&mut self) -> Result<()> {
        if self.eat(&Tok::Semi) || self.at(&Tok::RBrace) || self.at(&Tok::Eof) {
            return Ok(());
        }
        // Point at the end of the statement, not at whatever follows it.
        let end = self.tokens[self.index.saturating_sub(1)].end;
        let message = format!("expected `;` before {}", self.tok());
        Err(Error::new(end, message))
    }

    /// Parses `{ ... }` and an optional `;`.
    fn block<T>(&mut self, stmt: impl Fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let body = self.braces(stmt)?;
        self.eat(&Tok::Semi);
        Ok(body)
    }

    fn braces<T>(&mut self, stmt: impl Fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let open = self.pos();
        if !self.eat(&Tok::LBrace) {
            return self.unexpected("`{`");
        }
        self.nested(open, |p| {
            let mut body = Vec::new();
            while !p.eat(&Tok::RBrace) {
                if p.at(&Tok::Eof) {
                    return Err(Error::new(open, "`{` is never closed"));
                }
                body.push(stmt(p)?);
            }
            Ok(body)
        })
    }

    /// Parses items separated by commas, from the opening bracket at the current
    /// token to `close`. No trailing comma, except in lists of values.
    fn list<T>(&mut self, close: Tok, item: impl Fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        self.separated(close, false, item)
    }

    fn separated<T>(
        &mut self,
        close: Tok,
        trailing_comma: bool,
        item: impl Fn(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let open = self.pos();
        self.advance();
        self.nested(open, |p| {
            let mut items = Vec::new();
            if p.eat(&close) {
                return Ok(items);
            }
            loop {
                items.push(item(p)?);
                if p.eat(&close) {
                    return Ok(items);
                }
                if !p.eat(&Tok::Comma) {
                    return p.unexpected(&format!("`,` or {close}"));
                }
                if trailing_comma && p.eat(&close) {
                    return Ok(items);
                }
            }
        })
    }

    fn key(&mut self) -> Result<Key> {
        let pos = self.pos();
        let name = match self.tok() {
            Tok::Ident(name) if is_reserved(name) => {
                let message =
                    format!("`{name}` is a reserved word; write \"{name}\" to use it as a key");
                return Err(Error::new(pos, message));
            }
            Tok::Str(name) if name.is_empty() => {
                return Err(Error::new(pos, "keys cannot be empty"));
            }
            Tok::Ident(name) | Tok::Str(name) => name.clone(),
            _ => return self.unexpected("a key"),
        };
        self.advance();
        Ok(Key { name, pos })
    }

    fn path(&mut self, kind: PathKind) -> Result<Path> {
        let pos = self.pos();
        let mut segments = vec![Segment::Key(self.key()?)];
        while self.at(&Tok::Dot) {
            if self.next() == Some(&Tok::LBracket) && self.token(2) == Some(&Tok::StarStar) {
                if kind == PathKind::Declaration {
                    // The caller reads it, because it is not a step of the path.
                    break;
                }
                self.advance();
                let message = match kind {
                    PathKind::Config => "`**` is not allowed in a config; name each key",
                    _ => "`[**]` only declares fields, as in `any settings.[**];`",
                };
                return Err(Error::new(self.pos(), message));
            }
            self.advance();
            segments.push(if self.at(&Tok::LBracket) {
                Segment::List(self.key_list(kind)?)
            } else {
                Segment::Key(self.key()?)
            });
        }
        Ok(Path { segments, pos })
    }

    fn key_list(&mut self, kind: PathKind) -> Result<KeyList> {
        let pos = self.pos();
        let items = self.list(Tok::RBracket, |p| {
            let pos = p.pos();
            if p.at(&Tok::StarStar) {
                return Err(Error::new(pos, "`**` must be alone in its brackets"));
            }
            if !p.eat(&Tok::Star) {
                return p.key().map(Some);
            }
            if kind == PathKind::Config {
                let message = "`*` is not allowed in a config; name each key";
                return Err(Error::new(pos, message));
            }
            Ok(None)
        })?;
        if items.is_empty() {
            return Err(Error::new(pos, "key list is empty"));
        }

        let total = items.len();
        let keys: Vec<Key> = items.into_iter().flatten().collect();
        let stars = total - keys.len();
        if stars > 1 {
            return Err(Error::new(pos, "`*` appears more than once"));
        }
        let mut seen = HashSet::new();
        if let Some(key) = keys.iter().find(|key| !seen.insert(&key.name)) {
            let message = format!("key {:?} is listed more than once", key.name);
            return Err(Error::new(key.pos, message));
        }
        let declares_keys = kind == PathKind::Declaration && !self.at(&Tok::Dot);
        if stars == 1 && !keys.is_empty() && !declares_keys {
            let message = "`*` already selects every key; it can be combined with other keys \
                           only at the end of a typed declaration";
            return Err(Error::new(pos, message));
        }
        Ok(KeyList {
            keys,
            star: stars == 1,
            pos,
        })
    }

    /// Parses a number without its sign, if there is one here.
    fn unsigned_number(&mut self) -> Option<Number> {
        let number = match self.tok() {
            Tok::Int(value) => Number::Int(*value),
            Tok::Float { value, single } => Number::Float {
                value: *value,
                single: *single,
            },
            _ => return None,
        };
        self.advance();
        Some(number)
    }

    fn signed_number(&mut self) -> Result<Number> {
        let negative = self.eat(&Tok::Minus);
        match self.unsigned_number() {
            // Literals are never negative, so negating one cannot overflow.
            Some(Number::Int(value)) if negative => Ok(Number::Int(-value)),
            Some(Number::Float { value, single }) if negative => Ok(Number::Float {
                value: -value,
                single: -single,
            }),
            Some(number) => Ok(number),
            None => self.unexpected("a number"),
        }
    }

    // Templates

    fn template_stmt(&mut self, top_level: bool) -> Result<TemplateStmt> {
        let pos = self.pos();
        let kind = if self.at_import() {
            return Err(self.misplaced_import());
        } else if self.at_word("local") {
            match self.local(top_level)? {
                Definition::Local(local) => TemplateStmtKind::Local(local),
                Definition::Function(function) => TemplateStmtKind::Function(function),
            }
        } else if self.at_word("obj")
            && self.next() == Some(&Tok::LBracket)
            && !matches!(self.token(2), Some(Tok::Star | Tok::StarStar))
        {
            self.objects_field()?
        } else if self.at_word("obj") {
            self.advance();
            if self.at(&Tok::Question) && self.next() == Some(&Tok::LBracket) {
                return Err(Error::new(self.pos(), "the `?` belongs after the `[]`"));
            }
            if self.at(&Tok::Question) {
                let message = "objects always exist; make the fields inside it optional instead";
                return Err(Error::new(self.pos(), message));
            }
            let path = self.object_path()?;
            let body = if self.at_block() {
                self.template_block()?
            } else if self.at(&Tok::Eq) {
                self.advance();
                return self.unexpected("`{`");
            } else {
                self.end()?;
                Vec::new()
            };
            TemplateStmtKind::Object { path, body }
        } else if let Some(ty) = self.value_type()? {
            if self.at_function() {
                if !top_level {
                    let message = "functions are allowed only at the top level";
                    return Err(Error::new(pos, message));
                }
                if ty.is_any() {
                    return Err(Error::new(pos, "only fields can have the type `any`"));
                }
                TemplateStmtKind::Function(self.function(ty, false)?)
            } else {
                self.field(ty)?
            }
        } else {
            let path = self.path(PathKind::Selector)?;
            if self.at_block() {
                let body = self.template_block()?;
                TemplateStmtKind::Block { path, body }
            } else if self.eat(&Tok::Eq) {
                let value = self.value()?;
                self.end()?;
                TemplateStmtKind::Assign { path, value }
            } else {
                return self.unexpected("`=`, `{` or `.`");
            }
        };
        Ok(TemplateStmt { kind, pos })
    }

    /// Parses `obj[] a.b { ... }`.
    fn objects_field(&mut self) -> Result<TemplateStmtKind> {
        self.advance();
        self.advance();
        if !self.eat(&Tok::RBracket) {
            return self.unexpected("`]`");
        }
        if self.at(&Tok::LBracket) {
            return Err(Error::new(self.pos(), "lists cannot be nested"));
        }
        let optional = self.eat(&Tok::Question);
        let path = self.object_path()?;
        let separate = "set the default of a list of objects in a statement of its own, after \
                        the block that describes its items";
        if self.at(&Tok::Eq) && !self.at_block() {
            return Err(Error::new(self.pos(), separate));
        }
        if !self.at_block() {
            return self.unexpected("`{` and what each item contains");
        }
        let body = self.template_block()?;
        if self.at(&Tok::Eq) {
            return Err(Error::new(self.pos(), separate));
        }
        Ok(TemplateStmtKind::Objects {
            optional,
            path,
            body,
        })
    }

    /// Parses the declared path of an object or a list of objects.
    fn object_path(&mut self) -> Result<Path> {
        if !self.at_rest() {
            let path = self.path(PathKind::Declaration)?;
            if !self.at(&Tok::Dot) {
                return Ok(path);
            }
        }
        let message = "undeclared fields need a type other than `obj`, such as `any`";
        Err(Error::new(self.pos(), message))
    }

    fn at_block(&self) -> bool {
        self.at(&Tok::LBrace) || (self.at(&Tok::Eq) && self.next() == Some(&Tok::LBrace))
    }

    fn template_block(&mut self) -> Result<Vec<TemplateStmt>> {
        self.eat(&Tok::Eq);
        self.block(|p| p.template_stmt(false))
    }

    /// Parses a type such as `u8` or `string[]`, if there is one here.
    fn value_type(&mut self) -> Result<Option<ValueType>> {
        let Tok::Ident(name) = self.tok() else {
            return Ok(None);
        };
        // Otherwise it is a name, which it can still be.
        let before_name = matches!(
            self.next(),
            Some(Tok::Ident(_) | Tok::Str(_) | Tok::Question | Tok::LBracket)
        );
        if name == "any" && before_name {
            if !self.is_template {
                return self.unexpected("a type");
            }
            self.advance();
            if self.at(&Tok::LBracket) && self.next() == Some(&Tok::RBracket) {
                return Err(Error::new(self.pos(), "`any` already includes lists"));
            }
            return Ok(Some(ValueType {
                scalar: Scalar::Any,
                list: false,
            }));
        }
        let Some(scalar) = Scalar::from_name(name) else {
            return Ok(None);
        };
        self.advance();
        let list = !self.at_rest() && self.eat(&Tok::LBracket);
        if list && !self.eat(&Tok::RBracket) {
            return self.unexpected("`]`");
        }
        if self.at(&Tok::LBracket) && !self.at_rest() {
            return Err(Error::new(self.pos(), "lists cannot be nested"));
        }
        Ok(Some(ValueType { scalar, list }))
    }

    /// Parses a type that is not for a field, so it cannot be `any`.
    fn known_type(&mut self) -> Result<Option<ValueType>> {
        let pos = self.pos();
        match self.value_type()? {
            Some(ty) if ty.is_any() => Err(Error::new(pos, "only fields can have the type `any`")),
            ty => Ok(ty),
        }
    }

    /// Whether `[*]` or `[**]` comes next.
    fn at_rest(&self) -> bool {
        self.at(&Tok::LBracket) && matches!(self.next(), Some(Tok::Star | Tok::StarStar))
    }

    /// Parses the brackets of a statement for undeclared fields, and its end. Returns
    /// whether they can be blocks.
    fn rest(&mut self) -> Result<bool> {
        self.advance();
        let deep = self.at(&Tok::StarStar);
        self.advance();
        if !self.eat(&Tok::RBracket) {
            let message = match deep {
                true => "`**` must be alone in its brackets",
                false => "`*` must be alone in brackets without a path before them",
            };
            return Err(Error::new(self.pos(), message));
        }
        if self.at(&Tok::Eq) || self.at_limit() {
            let message = "undeclared fields cannot have a default, a range or allowed values";
            return Err(Error::new(self.pos(), message));
        }
        self.end()?;
        Ok(deep)
    }

    /// Parses a `local` variable or function.
    fn local(&mut self, top_level: bool) -> Result<Definition> {
        if !top_level {
            let message = "`local` is allowed only at the top level";
            return Err(Error::new(self.pos(), message));
        }
        self.advance();
        let Some(ty) = self.known_type()? else {
            return self.unexpected("a type other than `obj`");
        };
        if self.at_function() {
            return Ok(Definition::Function(self.function(ty, true)?));
        }
        Ok(Definition::Local(self.assigned(ty)?))
    }

    /// Parses a variable inside a function.
    fn variable(&mut self) -> Result<Local> {
        if self.at_word("local") {
            let message = "variables in a function are always local; remove `local`";
            return Err(Error::new(self.pos(), message));
        }
        match self.known_type()? {
            Some(ty) => self.assigned(ty),
            None => self.unexpected("a variable or `return`"),
        }
    }

    /// Parses the rest of a variable, after its type.
    fn assigned(&mut self, ty: ValueType) -> Result<Local> {
        let name = self.name()?;
        if !self.eat(&Tok::Eq) {
            return self.unexpected("`=`");
        }
        let value = self.expr()?;
        self.end()?;
        Ok(Local { ty, name, value })
    }

    /// Whether a function's name and parameters come next.
    fn at_function(&self) -> bool {
        matches!(self.tok(), Tok::Ident(_)) && self.next() == Some(&Tok::LParen)
    }

    /// Parses a function after its return type.
    fn function(&mut self, ty: ValueType, local: bool) -> Result<Function> {
        let name = self.name()?;
        if name.name == IMPORT {
            let message = "`import` is built in, so a function cannot have that name";
            return Err(Error::new(name.pos, message));
        }
        let params = self.list(Tok::RParen, |p| {
            let Some(ty) = p.known_type()? else {
                return p.unexpected("a parameter type");
            };
            let name = p.name()?;
            Ok(Param { ty, name })
        })?;
        let mut names = HashSet::new();
        for param in &params {
            if !names.insert(param.name.name.clone()) {
                let message = format!("parameter `{}` is listed more than once", param.name.name);
                return Err(Error::new(param.name.pos, message));
            }
        }
        let open = self.pos();
        if !self.eat(&Tok::LBrace) {
            return self.unexpected("`{`");
        }
        let (variables, body) = self.nested(open, |p| {
            let mut variables = Vec::new();
            while !p.at_word("return") {
                let variable = p.variable()?;
                if !names.insert(variable.name.name.clone()) {
                    let message = format!("`{}` is already defined", variable.name.name);
                    return Err(Error::new(variable.name.pos, message));
                }
                variables.push(variable);
            }
            p.advance();
            let body = p.expr()?;
            p.end()?;
            if !p.eat(&Tok::RBrace) {
                return p.unexpected("`}` after the `return` statement");
            }
            Ok((variables, body))
        })?;
        self.eat(&Tok::Semi);
        Ok(Function {
            local,
            ty,
            name,
            params,
            variables,
            body,
        })
    }

    /// Parses a name that expressions can use, so quotes are not allowed.
    fn name(&mut self) -> Result<Key> {
        match self.tok() {
            Tok::Ident(name) if is_reserved(name) => {
                let message =
                    format!("`{name}` is a reserved word, so it cannot be used as a name");
                Err(Error::new(self.pos(), message))
            }
            Tok::Ident(_) => self.key(),
            _ => self.unexpected("a name"),
        }
    }

    fn field(&mut self, ty: ValueType) -> Result<TemplateStmtKind> {
        let mark = self.pos();
        let optional = self.eat(&Tok::Question);
        let not_optional = "undeclared fields exist only if the config sets them; remove the `?`";
        if self.at_rest() {
            if optional {
                return Err(Error::new(mark, not_optional));
            }
            let rest = Rest {
                ty,
                deep: self.rest()?,
            };
            return Ok(TemplateStmtKind::Rest { path: None, rest });
        }
        if optional && self.at_function() {
            let message = "a function always returns a value; remove the `?`";
            return Err(Error::new(self.pos(), message));
        }
        if optional && self.at(&Tok::LBracket) {
            return Err(Error::new(self.pos(), "the `?` belongs after the `[]`"));
        }
        let path = self.path(PathKind::Declaration)?;
        if self.eat(&Tok::Dot) {
            if optional {
                return Err(Error::new(mark, not_optional));
            }
            let deep = self.rest()?;
            let (path, rest) = (Some(path), Rest { ty, deep });
            return Ok(TemplateStmtKind::Rest { path, rest });
        }
        if ty.is_any() && (self.at(&Tok::Eq) || self.at_limit()) {
            let message = "a field of type `any` cannot have a default, a range or allowed values";
            return Err(Error::new(self.pos(), message));
        }
        if optional && self.at(&Tok::Eq) {
            let message = "an optional field cannot have a default here, because it would \
                           never be left out; remove the `?`";
            return Err(Error::new(self.pos(), message));
        }
        let default = if self.eat(&Tok::Eq) {
            Some(self.expr()?)
        } else {
            None
        };
        let limit = match self.at_limit() {
            true => Some(self.limit()?),
            false => None,
        };
        self.end()?;
        Ok(TemplateStmtKind::Field {
            ty,
            optional,
            path,
            default,
            limit,
        })
    }

    /// Whether `in` or `each in` starts here. `each` is not reserved, but no name can
    /// follow a path or an expression.
    fn at_limit(&self) -> bool {
        self.at_word("in")
            || self.at_word("each") && matches!(self.next(), Some(Tok::Ident(name)) if name == "in")
    }

    fn limit(&mut self) -> Result<Limit> {
        let each = self.at_word("each");
        if each {
            self.advance();
        }
        self.advance();
        let pos = self.pos();
        let allowed = if self.eat(&Tok::LBracket) {
            Allowed::Values(self.allowed_values()?)
        } else {
            let min = self.signed_number()?;
            if !self.eat(&Tok::DotDot) {
                return self.unexpected("`..`");
            }
            Allowed::Range(min, self.signed_number()?)
        };
        Ok(Limit { each, allowed, pos })
    }

    fn allowed_values(&mut self) -> Result<Vec<(Literal, Pos)>> {
        let mut values = Vec::new();
        loop {
            let pos = self.pos();
            let value = match self.tok() {
                Tok::Str(text) => {
                    let text = text.clone();
                    self.advance();
                    Literal::String(text)
                }
                Tok::Int(_) | Tok::Float { .. } | Tok::Minus => {
                    Literal::Number(self.signed_number()?)
                }
                _ => return self.unexpected("a number or a string"),
            };
            values.push((value, pos));
            let more = self.eat(&Tok::Comma);
            if self.eat(&Tok::RBracket) {
                return Ok(values);
            }
            if !more {
                return self.unexpected("`,` or `]`");
            }
        }
    }

    // Expressions

    /// Parses the value of an assignment: an expression or a list of objects.
    fn value(&mut self) -> Result<Expr> {
        let pos = self.pos();
        let after = |count: usize| self.tokens.get(self.index + count).map(|t| &t.tok);
        let import = matches!(after(1), Some(Tok::Ident(name)) if name == IMPORT)
            && after(2) == Some(&Tok::LParen);
        if !self.at(&Tok::LBracket) || !(import || after(1) == Some(&Tok::LBrace)) {
            return self.expr();
        }
        let items = self.separated(Tok::RBracket, true, |p| {
            let pos = p.pos();
            let body = if p.at_import() {
                vec![p.import()?]
            } else {
                p.braces(|p| p.config_stmt(false))?
            };
            Ok(ObjectItem { body, pos })
        })?;
        let kind = ExprKind::Objects(items);
        Ok(Expr { kind, pos })
    }

    fn expr(&mut self) -> Result<Expr> {
        let op = |tok: &Tok| match tok {
            Tok::Plus => Some(BinaryOp::Add),
            Tok::Minus => Some(BinaryOp::Sub),
            _ => None,
        };
        self.chain(op, Self::term)
    }

    fn term(&mut self) -> Result<Expr> {
        let op = |tok: &Tok| match tok {
            Tok::Star => Some(BinaryOp::Mul),
            Tok::Slash => Some(BinaryOp::Div),
            _ => None,
        };
        self.chain(op, Self::unary)
    }

    fn chain(
        &mut self,
        op: impl Fn(&Tok) -> Option<BinaryOp>,
        operand: impl Fn(&mut Self) -> Result<Expr>,
    ) -> Result<Expr> {
        let first = operand(self)?;
        let mut rest = Vec::new();
        while let Some(kind) = op(self.tok()) {
            let pos = self.pos();
            self.advance();
            rest.push((Op { kind, pos }, operand(self)?));
        }
        if rest.is_empty() {
            return Ok(first);
        }
        let pos = first.pos;
        let kind = ExprKind::Chain(Box::new(first), rest);
        Ok(Expr { kind, pos })
    }

    fn unary(&mut self) -> Result<Expr> {
        let pos = self.pos();
        if !self.eat(&Tok::Minus) {
            return self.primary();
        }
        let kind = ExprKind::Neg(Box::new(self.primary()?));
        Ok(Expr { kind, pos })
    }

    fn primary(&mut self) -> Result<Expr> {
        let pos = self.pos();
        if let Some(number) = self.unsigned_number() {
            let kind = ExprKind::Number(number);
            return Ok(Expr { kind, pos });
        }
        let kind = match self.tok() {
            Tok::Str(value) => ExprKind::String(value.clone()),
            Tok::CurrentKey => ExprKind::CurrentKey,
            Tok::Ident(name) if name == "true" => ExprKind::Bool(true),
            Tok::Ident(name) if name == "false" => ExprKind::Bool(false),
            Tok::Ident(_) if self.at_import() => return Err(self.misplaced_import()),
            Tok::Ident(_) if self.next() == Some(&Tok::LParen) => {
                let name = self.key()?;
                let kind = ExprKind::Call(name, self.list(Tok::RParen, Self::expr)?);
                return Ok(Expr { kind, pos });
            }
            Tok::Ident(_) => {
                let mut keys = vec![self.key()?];
                while self.eat(&Tok::Dot) {
                    keys.push(self.key()?);
                }
                let kind = ExprKind::Ref(keys);
                return Ok(Expr { kind, pos });
            }
            Tok::LBracket => {
                let kind = ExprKind::List(self.separated(Tok::RBracket, true, Self::expr)?);
                return Ok(Expr { kind, pos });
            }
            Tok::LParen => {
                self.advance();
                return self.nested(pos, |p| {
                    let inner = p.expr()?;
                    if !p.eat(&Tok::RParen) {
                        return p.unexpected("`)`");
                    }
                    Ok(inner)
                });
            }
            _ => return self.unexpected("a value"),
        };
        self.advance();
        Ok(Expr { kind, pos })
    }

    // Configs

    fn config_stmt(&mut self, top_level: bool) -> Result<ConfigStmt> {
        let pos = self.pos();
        if self.at_word("local") {
            return Ok(match self.local(top_level)? {
                Definition::Local(local) => ConfigStmt::Local(local),
                Definition::Function(function) => ConfigStmt::Function(function),
            });
        }
        if self.at_import() {
            let import = self.import()?;
            self.end()?;
            return Ok(import);
        }
        if let Tok::Ident(name) = self.tok() {
            let declares = matches!(
                self.next(),
                Some(Tok::Ident(_) | Tok::Str(_) | Tok::LBracket)
            );
            if declares && is_reserved(name) {
                let message = format!(
                    "`{name}` is not allowed here in a config; declare fields in the template, \
                     or write `local` first for a local variable or function"
                );
                return Err(Error::new(pos, message));
            }
        }
        let path = self.path(PathKind::Config)?;
        if self.at_block() {
            self.eat(&Tok::Eq);
            let body = self.block(|p| p.config_stmt(false))?;
            return Ok(ConfigStmt::Block { path, body });
        }
        if !self.eat(&Tok::Eq) {
            return self.unexpected("`=`, `{` or `.`");
        }
        if self.at_import() {
            let body = vec![self.import()?];
            self.end()?;
            return Ok(ConfigStmt::Block { path, body });
        }
        let value = self.value()?;
        self.end()?;
        Ok(ConfigStmt::Assign { path, value })
    }

    /// Parses `import("./path")`.
    fn import(&mut self) -> Result<ConfigStmt> {
        if self.is_template {
            return Err(self.misplaced_import());
        }
        let pos = self.pos();
        self.advance();
        self.advance();
        let Tok::Str(path) = self.tok() else {
            return self.unexpected("the path of a file in quotes");
        };
        let path = path.clone();
        let mistake = if path.contains('\\') {
            Some("paths in imports use `/` on every system, not `\\`")
        } else if !path.starts_with("./") && !path.starts_with("../") {
            Some("the path must start with `./` or `../`, and is relative to this file")
        } else {
            None
        };
        if let Some(message) = mistake {
            return Err(Error::new(self.pos(), message));
        }
        self.advance();
        if !self.eat(&Tok::RParen) {
            return self.unexpected("`)`; the path must be plain text in quotes");
        }
        Ok(ConfigStmt::Import(Import { path, pos }))
    }

    /// The error for an import where there cannot be one.
    fn misplaced_import(&self) -> Error {
        let message = if self.is_template {
            "a template cannot import files"
        } else {
            "`import` gives a block, so it cannot be part of an expression"
        };
        Error::new(self.pos(), message)
    }
}
