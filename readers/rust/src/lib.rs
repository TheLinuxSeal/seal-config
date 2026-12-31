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
//! quote must be quoted, as in `profiles."v1.0".name`; `quote_key` does this.

mod parser;
mod value;

pub use value::{FromValue, Value};

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use value::Kind;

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
    /// The path of this object from the root, for error messages.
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
        let (value, keys) = self.find(path)?;
        if let Kind::Object(_) = value.0 {
            return Err(self.error(&keys, "is an object, not a value"));
        }
        T::from_value(value).map_err(|message| self.error(&keys, &message))
    }

    /// Finds an object inside this one.
    pub fn object(&self, path: &str) -> Result<&Config, Error> {
        let (value, keys) = self.find(path)?;
        match &value.0 {
            Kind::Object(object) => Ok(object),
            _ => Err(self.error(&keys, "is a value, not an object")),
        }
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

    fn find(&self, path: &str) -> Result<(&Value, Vec<String>), Error> {
        let keys = parser::parse_path(path)
            .ok_or_else(|| Error(format!("invalid path {}", quote(path))))?;
        let mut object = self;
        for (i, key) in keys.iter().enumerate() {
            let Some(value) = object.values.get(key) else {
                return Err(self.error(&keys[..=i], "does not exist"));
            };
            if i + 1 == keys.len() {
                return Ok((value, keys));
            }
            match &value.0 {
                Kind::Object(child) => object = child,
                _ => return Err(self.error(&keys[..=i], "is a value, not an object")),
            }
        }
        Err(Error(format!("invalid path {}", quote(path))))
    }

    /// Describes a problem at a path inside this object.
    fn error(&self, keys: &[String], problem: &str) -> Error {
        let path = show_path(self.path.iter().chain(keys));
        Error(format!("`{path}` {problem}"))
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

pub(crate) fn show_path<'a>(keys: impl Iterator<Item = &'a String>) -> String {
    keys.map(|key| quote_key(key)).collect::<Vec<_>>().join(".")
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
