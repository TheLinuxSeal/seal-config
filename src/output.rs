//! Writes compiled files.

use crate::parser::show_key;
use crate::{ConfigFiles, Node};
use sha2::{Digest, Sha256};
use std::fmt::Write;

/// The version of the compiled format.
pub const FORMAT_VERSION: u32 = 1;

/// Writes a compiled file: a header line, then the body.
pub fn to_compiled(root: &Node, template: &str, config: &ConfigFiles) -> String {
    let mut out = format!("//sealconf {FORMAT_VERSION} ");
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(template));
    for file in config.files() {
        hash.update(Sha256::digest(&file.text));
    }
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
            Node::List(items) => {
                out.push_str("=[");
                for (i, fields) in items.iter().enumerate() {
                    out.push_str(if i == 0 { "{" } else { ",{" });
                    write_fields(fields, out);
                    out.push('}');
                }
                out.push(']');
            }
            Node::Value(value) => {
                let _ = write!(out, "={value}");
            }
        }
        if i + 1 < fields.len() && !matches!(node, Node::Object(_)) {
            out.push(';');
        }
    }
}
