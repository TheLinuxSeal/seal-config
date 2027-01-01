// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT

//! Reads compiled Seal Config files (`.slcfc`).
//!
//! ```
//! # let text = format!("//sealconf 1 {}\nprofiles{{small{{name=\"Small\";sizes=[1,2]}}}}", "0".repeat(64));
//! use sealconf_reader::Config;
//!
//! let config = Config::parse(&text)?; // or Config::load("game.slcfc")
//! let name: &str = config.get("profiles.small.name")?;
//! let sizes: Vec<u8> = config.get("profiles.small.sizes")?;
//!
//! let profiles = config.object("profiles")?;
//! for key in profiles.keys() {
//!     let profile = profiles.object(&sealconf_reader::quote_key(key))?;
//!     println!("{key}: {}", profile.get::<String>("name")?);
//! }
//! # Ok::<(), sealconf_reader::Error>(())
//! ```
//!
//! Paths separate keys with dots. A key that contains a dot or starts with a
//! quote must be quoted, as in `profiles."v1.0".name`; `quote_key` does this. A
//! number selects an item of a list, counted from 0, as in `addresses.0.port`.

mod parser;
mod value;

pub use value::{FromValue, Kind, Value};

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use value::Data;

/// The version of the compiled format that this reader understands.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl Error {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// A compiled config, or one of the objects inside it.
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// The path of this object from the root, for error messages. Keys are quoted
    /// where they need it.
    path: Vec<String>,
    keys: Vec<String>,
    values: HashMap<String, Value>,
}

impl Config {
    pub fn load(file: impl AsRef<Path>) -> Result<Config, Error> {
        let file = file.as_ref();
        let located = |message: String| Error(format!("{}: {message}", file.display()));
        let text = std::fs::read_to_string(file).map_err(|e| located(e.to_string()))?;
        Config::parse(&text).map_err(|e| located(e.0))
    }

    pub fn parse(text: &str) -> Result<Config, Error> {
        parser::parse(text)
    }

    /// Reads a value, checking that it fits the requested type: any integer or
    /// float type, `bool`, `String`, `&str`, or a `Vec` of these.
    pub fn get<'a, T: FromValue<'a>>(&'a self, path: &str) -> Result<T, Error> {
        let (value, mut shown) = self.find(path)?;
        T::from_value(value).map_err(|mismatch| {
            shown.extend(mismatch.item.map(|index| index.to_string()));
            self.error(&shown, &mismatch.message)
        })
    }

    /// Finds an object inside this one.
    pub fn object(&self, path: &str) -> Result<&Config, Error> {
        let (value, shown) = self.find(path)?;
        self.as_object(value, &shown)
    }

    /// Finds every object in a list of objects.
    pub fn objects(&self, path: &str) -> Result<Vec<&Config>, Error> {
        let (value, shown) = self.find(path)?;
        let Data::List(items) = &value.0 else {
            let message = format!("should be a list of objects, but is {}", value.describe());
            return Err(self.error(&shown, &message));
        };
        let item = |(i, item): (usize, _)| {
            let mut shown = shown.clone();
            shown.push(i.to_string());
            self.as_object(item, &shown)
        };
        items.iter().enumerate().map(item).collect()
    }

    /// The number of items in a list of any kind.
    pub fn length(&self, path: &str) -> Result<usize, Error> {
        let (value, shown) = self.find(path)?;
        match &value.0 {
            Data::List(items) => Ok(items.len()),
            _ => {
                let message = format!("should be a list, but is {}", value.describe());
                Err(self.error(&shown, &message))
            }
        }
    }

    /// What is at a path, for fields whose type the application does not know.
    pub fn kind(&self, path: &str) -> Result<Kind, Error> {
        self.find(path).map(|(value, _)| value.kind())
    }

    /// Whether there is a value or an object at a path.
    pub fn contains(&self, path: &str) -> bool {
        self.find(path).is_ok()
    }

    /// The names of the values and objects directly inside this object, in the
    /// order of the file.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().map(String::as_str)
    }

    /// Finds a value. Also returns its path inside this object, for messages.
    fn find(&self, path: &str) -> Result<(&Value, Vec<String>), Error> {
        let keys = parser::parse_path(path)
            .ok_or_else(|| Error(format!("invalid path {}", quote(path))))?;
        let mut shown = Vec::new();
        let mut found: Option<&Value> = None;
        for key in keys {
            let object = match found.map(|value| &value.0) {
                None => self,
                Some(Data::Object(object)) => object,
                Some(Data::List(items)) if parser::is_index(&key) => {
                    found = key.parse().ok().and_then(|index: usize| items.get(index));
                    shown.push(key);
                    if found.is_none() {
                        let count = items.len();
                        let plural = if count == 1 { "" } else { "s" };
                        let message = format!("does not exist; the list has {count} item{plural}");
                        return Err(self.error(&shown, &message));
                    }
                    continue;
                }
                Some(kind) => return Err(self.error(&shown, not_an_object(kind))),
            };
            shown.push(quote_key(&key));
            found = object.values.get(&key);
            if found.is_none() {
                return Err(self.error(&shown, "does not exist"));
            }
        }
        // A valid path has at least one key.
        found
            .map(|value| (value, shown))
            .ok_or_else(|| Error(format!("invalid path {}", quote(path))))
    }

    fn as_object<'a>(&self, value: &'a Value, shown: &[String]) -> Result<&'a Config, Error> {
        match &value.0 {
            Data::Object(object) => Ok(object),
            kind => Err(self.error(shown, not_an_object(kind))),
        }
    }

    /// Describes a problem at a path inside this object.
    fn error(&self, shown: &[String], problem: &str) -> Error {
        let path = [self.path.as_slice(), shown].concat().join(".");
        Error(format!("`{path}` {problem}"))
    }
}

fn not_an_object(kind: &Data) -> &'static str {
    match kind {
        Data::List(_) => "is a list, not an object",
        _ => "is a value, not an object",
    }
}

/// Returns the source hash in a compiled file's header without reading the
/// rest: `SHA-256(SHA-256(template) || SHA-256(config))`, in hexadecimal.
pub fn source_hash(text: &str) -> Result<&str, Error> {
    parser::parse_header(text).map(|(hash, _)| hash)
}

/// Writes a key so that it can be used in a path, whatever it contains.
pub fn quote_key(key: &str) -> String {
    if is_ident(key) {
        key.to_string()
    } else {
        quote(key)
    }
}

fn is_ident(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn quote(text: &str) -> String {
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
