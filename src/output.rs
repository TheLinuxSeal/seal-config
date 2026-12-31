//! Writes compiled files and exports.

use crate::parser::{show_key, show_path};
use crate::{Data, Node};
use sha2::{Digest, Sha256};
use std::fmt::Write;

/// The version of the compiled format.
pub const FORMAT_VERSION: u32 = 1;

/// Writes a compiled file: a header line, then the body.
pub fn to_compiled(root: &Node, template: &str, config: &str) -> String {
    let mut out = format!("//sealconf {FORMAT_VERSION} ");
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(template));
    hash.update(Sha256::digest(config));
    for byte in hash.finalize() {
        // Writing to a string cannot fail.
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    if let Node::Object(fields) = root {
        write_fields(fields, &mut out);
    }
    out
}

fn write_fields(fields: &[(String, Node)], out: &mut String) {
    for (i, (name, node)) in fields.iter().enumerate() {
        out.push_str(&show_key(name));
        match node {
            Node::Object(fields) => {
                out.push('{');
                write_fields(fields, out);
                out.push('}');
            }
            Node::Value(value) => {
                let _ = write!(out, "={value}");
                if i + 1 < fields.len() {
                    out.push(';');
                }
            }
        }
    }
}

/// A file written in another format.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    pub text: String,
    /// Values that are correct in the file but that some programs may misread.
    pub warnings: Vec<String>,
}

/// The largest integer that programs storing numbers as `f64` read exactly.
const MAX_SAFE_INT: u128 = (1 << 53) - 1;

pub fn to_json(root: &Node) -> Export {
    let mut writer = JsonWriter {
        out: String::new(),
        path: Vec::new(),
        warnings: Vec::new(),
    };
    writer.node(root);
    writer.out.push('\n');
    Export {
        text: writer.out,
        warnings: writer.warnings,
    }
}

struct JsonWriter<'a> {
    out: String,
    path: Vec<&'a str>,
    warnings: Vec<String>,
}

impl<'a> JsonWriter<'a> {
    fn node(&mut self, node: &'a Node) {
        let fields = match node {
            Node::Value(value) => return self.value(value),
            Node::Object(fields) if fields.is_empty() => return self.out.push_str("{}"),
            Node::Object(fields) => fields,
        };
        self.out.push('{');
        for (i, (name, child)) in fields.iter().enumerate() {
            self.out.push_str(if i == 0 { "\n" } else { ",\n" });
            self.path.push(name);
            self.indent();
            json_string(name, &mut self.out);
            self.out.push_str(": ");
            self.node(child);
            self.path.pop();
        }
        self.out.push('\n');
        self.indent();
        self.out.push('}');
    }

    fn indent(&mut self) {
        self.out.push_str(&"  ".repeat(self.path.len()));
    }

    fn value(&mut self, value: &Data) {
        match value {
            Data::Int(value) => {
                if value.unsigned_abs() > MAX_SAFE_INT {
                    let path = show_path(&self.path);
                    self.warnings.push(format!(
                        "`{path}`: many JSON readers cannot store {value} exactly"
                    ));
                }
                self.out.push_str(&value.to_string());
            }
            Data::F32(value) => self.out.push_str(&portable_float(&format!("{value:?}"))),
            Data::F64(value) => self.out.push_str(&portable_float(&format!("{value:?}"))),
            Data::Bool(value) => self.out.push_str(&value.to_string()),
            Data::String(value) => json_string(value, &mut self.out),
            Data::List(items) => {
                self.out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.value(item);
                }
                self.out.push(']');
            }
        }
    }
}

/// Turns Rust's shortest form of a float, such as `1e16`, into one that every
/// export format reads as a float: `1.0e+16`.
fn portable_float(text: &str) -> String {
    let Some((digits, exponent)) = text.split_once('e') else {
        return text.to_string();
    };
    let fraction = if digits.contains('.') { "" } else { ".0" };
    let sign = if exponent.starts_with('-') { "" } else { "+" };
    format!("{digits}{fraction}e{sign}{exponent}")
}

fn json_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
