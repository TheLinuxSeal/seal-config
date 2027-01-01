// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT

use crate::value::{Data, Value};
use crate::{Config, Error, FORMAT_VERSION, quote_key};

/// The compiler never nests objects deeper than this.
const MAX_NESTING: usize = 128;

/// Checks the header and returns the source hash and the body.
pub fn parse_header(text: &str) -> Result<(&str, &str), Error> {
    let invalid = || Error::new("1:1: not a compiled Seal Config file");
    let (header, body) = text.split_once('\n').ok_or_else(invalid)?;
    let header = header.strip_prefix("//sealconf ").ok_or_else(invalid)?;
    let (version, hash) = header.split_once(' ').ok_or_else(invalid)?;
    if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    if version != FORMAT_VERSION.to_string() {
        return Err(Error::new(format!(
            "1:1: unsupported format version {version}"
        )));
    }
    let is_hex = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if hash.len() != 64 || !hash.bytes().all(is_hex) {
        return Err(invalid());
    }
    Ok((hash, body))
}

pub fn parse(text: &str) -> Result<Config, Error> {
    let (_, body) = parse_header(text)?;
    let mut parser = Parser {
        rest: body,
        line: 2,
        column: 1,
        path: Vec::new(),
    };
    parser.object()
}

/// Splits a path given by the application into keys.
pub fn parse_path(path: &str) -> Option<Vec<String>> {
    let mut parser = Parser {
        rest: path,
        line: 1,
        column: 1,
        path: Vec::new(),
    };
    let mut keys = Vec::new();
    loop {
        let key = if parser.peek() == Some('"') {
            parser.string().ok()?
        } else {
            parser.take_while(|c| c != '.').to_string()
        };
        if key.is_empty() {
            return None;
        }
        keys.push(key);
        match parser.bump() {
            None => return Some(keys),
            Some('.') => {}
            Some(_) => return None,
        }
    }
}

/// Whether part of a path can select an item of a list.
pub fn is_index(text: &str) -> bool {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    digits && (text == "0" || !text.starts_with('0'))
}

struct Parser<'a> {
    rest: &'a str,
    line: usize,
    column: usize,
    /// The path to the current place, for messages.
    path: Vec<String>,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.rest = &self.rest[c.len_utf8()..];
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.bump();
        }
        found
    }

    fn take_while(&mut self, accept: impl Fn(char) -> bool) -> &'a str {
        let start = self.rest;
        while self.peek().is_some_and(&accept) {
            self.bump();
        }
        &start[..start.len() - self.rest.len()]
    }

    fn position(&self) -> (usize, usize) {
        (self.line, self.column)
    }

    fn error<T>(&self, (line, column): (usize, usize), message: &str) -> Result<T, Error> {
        Err(Error::new(format!("{line}:{column}: {message}")))
    }

    fn unexpected<T>(&self, expected: &str) -> Result<T, Error> {
        let found = match self.peek() {
            Some(c) => format!("`{c}`"),
            None => "end of file".to_string(),
        };
        self.error(
            self.position(),
            &format!("expected {expected}, found {found}"),
        )
    }

    /// Parses fields up to the end of the object, or of the file for the root.
    fn object(&mut self) -> Result<Config, Error> {
        let root = self.path.is_empty();
        let mut object = Config {
            path: self.path.clone(),
            ..Config::default()
        };
        let mut need_key = false;
        loop {
            let at_end = if root {
                self.peek().is_none()
            } else {
                self.peek() == Some('}')
            };
            if at_end && !need_key {
                self.bump();
                return Ok(object);
            }

            let start = self.position();
            let key = self.key(root || need_key)?;
            self.enter(quote_key(&key), start)?;
            if object.values.contains_key(&key) {
                let message = format!("`{}` appears twice", self.path.join("."));
                return self.error(start, &message);
            }
            let value = if self.eat('{') {
                need_key = false;
                Value(Data::Object(self.object()?))
            } else if self.eat('=') {
                let value = self.value()?;
                need_key = self.eat(';');
                let ends = self.peek().is_none() && root || self.peek() == Some('}') && !root;
                if !need_key && !ends {
                    return self.unexpected(if root { "`;`" } else { "`;` or `}`" });
                }
                value
            } else {
                return self.unexpected("`=` or `{`");
            };
            self.path.pop();
            object.keys.push(key.clone());
            object.values.insert(key, value);
        }
    }

    /// Goes one level deeper, to a part of the path that starts at `start`.
    fn enter(&mut self, shown: String, start: (usize, usize)) -> Result<(), Error> {
        self.path.push(shown);
        if self.path.len() > MAX_NESTING {
            let message = format!("nested more than {MAX_NESTING} levels deep");
            return self.error(start, &message);
        }
        Ok(())
    }

    fn key(&mut self, only_key: bool) -> Result<String, Error> {
        let start = self.position();
        match self.peek() {
            Some('"') => {
                let key = self.string()?;
                if key.is_empty() {
                    return self.error(start, "keys cannot be empty");
                }
                Ok(key)
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let key = self.take_while(|c| c.is_ascii_alphanumeric() || c == '_');
                Ok(key.to_string())
            }
            _ => self.unexpected(if only_key { "a key" } else { "a key or `}`" }),
        }
    }

    fn value(&mut self) -> Result<Value, Error> {
        if !self.eat('[') {
            return self.single_value();
        }
        let mut items = Vec::new();
        if self.eat(']') {
            return Ok(Value(Data::List(items)));
        }
        // A list holds either objects or plain values.
        let objects = self.peek() == Some('{');
        loop {
            if objects {
                let start = self.position();
                if !self.eat('{') {
                    return self.unexpected("`{`");
                }
                self.enter(items.len().to_string(), start)?;
                items.push(Value(Data::Object(self.object()?)));
                self.path.pop();
            } else if self.peek() == Some('[') {
                return self.error(self.position(), "lists cannot be nested");
            } else {
                items.push(self.single_value()?);
            }
            if self.eat(']') {
                return Ok(Value(Data::List(items)));
            }
            if !self.eat(',') {
                return self.unexpected("`,` or `]`");
            }
        }
    }

    fn single_value(&mut self) -> Result<Value, Error> {
        match self.peek() {
            Some('"') => Ok(Value(Data::String(self.string()?))),
            Some('0'..='9' | '-') => self.number(),
            _ => {
                for (word, value) in [("true", true), ("false", false)] {
                    if self.rest.starts_with(word) {
                        word.chars().for_each(|_| {
                            self.bump();
                        });
                        return Ok(Value(Data::Bool(value)));
                    }
                }
                self.unexpected("a value")
            }
        }
    }

    fn number(&mut self) -> Result<Value, Error> {
        let start = self.position();
        let text = self.take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'));
        let Some(is_float) = check_number(text) else {
            return self.error(start, "invalid number");
        };
        if is_float {
            if text.parse::<f64>().is_ok_and(f64::is_finite) {
                return Ok(Value(Data::Float(text.to_string())));
            }
        } else if let Ok(int) = text.parse::<i128>()
            && (i64::MIN.into()..=u64::MAX.into()).contains(&int)
        {
            return Ok(Value(Data::Int(int)));
        }
        self.error(start, "number is out of range")
    }

    fn string(&mut self) -> Result<String, Error> {
        let start = self.position();
        self.bump();
        let mut out = String::new();
        loop {
            let position = self.position();
            match self.bump() {
                None => return self.error(start, "string is missing its closing `\"`"),
                Some('"') => return Ok(out),
                Some('\n' | '\r' | '\t') => {
                    return self.error(position, "line breaks and tabs must be escaped");
                }
                Some('\\') => out.push(match self.bump() {
                    Some('"') => '"',
                    Some('\\') => '\\',
                    Some('n') => '\n',
                    Some('r') => '\r',
                    Some('t') => '\t',
                    _ => return self.error(position, "unknown escape"),
                }),
                Some(c) => out.push(c),
            }
        }
    }
}

/// Checks a number's form: `-?(0|[1-9][0-9]*)(\.[0-9]+)?(e-?[0-9]+)?`. Returns
/// whether it is a float, or `None` if it is invalid.
fn check_number(text: &str) -> Option<bool> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let text = text.strip_prefix('-').unwrap_or(text);
    let (text, exponent) = match text.split_once('e') {
        Some((text, exponent)) => (text, Some(exponent)),
        None => (text, None),
    };
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (text, None),
    };
    let valid = digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && fraction.is_none_or(digits)
        && exponent.is_none_or(|e| digits(e.strip_prefix('-').unwrap_or(e)));
    valid.then_some(fraction.is_some() || exponent.is_some())
}
