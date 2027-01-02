//! Compiler for Seal Config. See `SPEC.md` for the language.

mod assist;
pub mod ast;
mod builtins;
mod config;
mod error;
mod eval;
mod export;
mod files;
mod lexer;
mod limit;
mod outline;
mod output;
mod parser;
mod rules;
mod tree;
mod types;

pub use assist::{
    Declaration, Description, ImportPath, Mount, Suggestion, SuggestionKind, declarations,
    describe, import_paths, suggest, suggest_string, unfinished_import,
};
pub use error::{Diagnostic, Error, Note, Pos, Result, Source};
pub use export::{Export, Format, export};
pub use files::{ConfigFile, ConfigFiles, Imported, MAX_IMPORT_DEPTH, read_import, real_path};
pub use outline::Outline;
pub use output::{FORMAT_VERSION, to_compiled};
pub use parser::{MAX_NESTING, parse_config, parse_template};
pub use tree::{Node, check_template, resolve, resolve_with_origins};
pub use types::Data;

/// The fields of an object with their names, in order.
pub type Fields = Vec<(String, Node)>;

/// The most fields and objects a template or config may expand to. Nested key
/// lists multiply, so a small file could otherwise use unlimited memory.
pub const MAX_FIELDS: usize = 1_000_000;

/// Checks that a file is UTF-8, reporting the position of the first bad byte.
pub fn decode(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|e| {
        let valid = String::from_utf8_lossy(&bytes[..e.valid_up_to()]);
        let mut pos = Pos::START;
        valid.chars().for_each(|c| pos.advance(c));
        Error::new(pos, "file is not valid UTF-8")
    })
}

/// Parses, checks and evaluates a template and a config without imports.
pub fn load(template: &str, config: &str) -> std::result::Result<Node, Vec<Diagnostic>> {
    load_files(template, &ConfigFiles::single(config))
}

/// Parses, checks and evaluates a template and a config with everything it imports.
pub fn load_files(
    template: &str,
    config: &ConfigFiles,
) -> std::result::Result<Node, Vec<Diagnostic>> {
    load_with_origins(template, config).map(|(root, _)| root)
}

/// Like [`load_files`], and also gives the file of each value; see
/// [`resolve_with_origins`].
pub fn load_with_origins(
    template: &str,
    config: &ConfigFiles,
) -> std::result::Result<(Node, Node), Vec<Diagnostic>> {
    let template = parse_template(template).map_err(|e| vec![Source::Template.error(e)])?;
    resolve_with_origins(&template, config)
}

/// Compiles a template and a config without imports into the text of a compiled file.
pub fn compile(template: &str, config: &str) -> std::result::Result<String, Vec<Diagnostic>> {
    let config = ConfigFiles::single(config);
    let root = load_files(template, &config)?;
    Ok(output::to_compiled(&root, template, &config))
}
