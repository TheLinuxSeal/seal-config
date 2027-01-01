//! Reads a config together with the files that it imports.

use crate::ast::{ConfigStmt, ExprKind};
use crate::error::Note;
use crate::{Diagnostic, Error, Pos, Source, decode, parse_config};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How deeply imported files may import others.
pub const MAX_IMPORT_DEPTH: usize = 128;

/// What an imported file's real path and contents are, or why it cannot be read.
pub type Imported = Result<(PathBuf, Vec<u8>), String>;

/// A config and all the files that it imports, even if some of them have mistakes.
#[derive(Debug)]
pub struct ConfigFiles {
    files: Vec<ConfigFile>,
    errors: Vec<Diagnostic>,
}

#[derive(Debug)]
pub struct ConfigFile {
    /// Without symbolic links, if it is an imported file.
    pub path: PathBuf,
    pub text: String,
    pub(crate) stmts: Vec<ConfigStmt>,
    /// Which file each path in an import leads to.
    pub(crate) imports: HashMap<String, usize>,
    /// The first import of this file: in which file, and where.
    importer: Option<(usize, Pos)>,
}

impl ConfigFiles {
    /// A config that cannot import anything.
    pub fn single(text: &str) -> Self {
        let refuse = |_: &Path| Err("imports are not allowed here".to_string());
        Self::read(PathBuf::new(), text, refuse)
    }

    /// Reads everything that a config imports. Imports are relative to the folder of
    /// `path`. `import` reads one file; see [`read_import`].
    pub fn read(path: PathBuf, text: &str, import: impl FnMut(&Path) -> Imported) -> Self {
        let files = Self {
            files: Vec::new(),
            errors: Vec::new(),
        };
        let mut reader = Reader {
            files,
            active: Vec::new(),
            import,
        };
        reader.add(path, text.to_string(), None);
        reader.files
    }

    /// Every file once, in the order of the first import. Starts with the config
    /// itself. [`Source::Config`] holds an index into this.
    pub fn files(&self) -> &[ConfigFile] {
        &self.files
    }

    /// Files that cannot be read, and mistakes in their syntax.
    pub fn errors(&self) -> &[Diagnostic] {
        &self.errors
    }

    /// Describes a mistake in a file, and where that file is first imported.
    pub(crate) fn diagnostic(&self, file: usize, error: Error) -> Diagnostic {
        let mut diagnostic = Source::Config(file).error(error);
        let mut importer = self.files[file].importer;
        while let Some((file, pos)) = importer {
            diagnostic.notes.push(Note::imported(file, pos));
            importer = self.files[file].importer;
        }
        diagnostic
    }
}

/// The path of a file without symbolic links, `.` or `..`.
pub fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    let path = path.canonicalize()?;
    // Windows adds a prefix that means nothing to most people and programs.
    let simple = path.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    Ok(match simple {
        Some(simple) if cfg!(windows) && !simple.starts_with("UNC") => simple.into(),
        _ => path,
    })
}

/// Reads an imported file from the disk.
pub fn read_import(path: &Path) -> Imported {
    let explain = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::NotFound => "there is no such file".to_string(),
        _ => error.to_string(),
    };
    let path = real_path(path).map_err(explain)?;
    // Reading a device or a pipe might never end.
    if !path.metadata().map_err(explain)?.is_file() {
        return Err("it is not a file".to_string());
    }
    let bytes = std::fs::read(&path).map_err(explain)?;
    Ok((path, bytes))
}

struct Reader<F> {
    files: ConfigFiles,
    /// The file being read, and those that led to it.
    active: Vec<usize>,
    import: F,
}

impl<F: FnMut(&Path) -> Imported> Reader<F> {
    fn add(&mut self, path: PathBuf, text: String, importer: Option<(usize, Pos)>) -> usize {
        let index = self.files.files.len();
        let (stmts, error) = match parse_config(&text) {
            Ok(stmts) => (stmts, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut found = Vec::new();
        find_imports(&stmts, &mut found);
        self.files.files.push(ConfigFile {
            path,
            text,
            stmts,
            imports: HashMap::new(),
            importer,
        });
        if let Some(error) = error {
            self.mistake(index, error);
        }
        self.active.push(index);
        for (path, pos) in found {
            if self.files.files[index].imports.contains_key(&path) {
                continue;
            }
            match self.follow(index, &path, pos) {
                Ok(target) => {
                    self.files.files[index].imports.insert(path, target);
                }
                Err(message) => self.mistake(index, Error::new(pos, message)),
            }
        }
        self.active.pop();
        index
    }

    /// Finds the file that an import leads to, and reads it if it is new.
    fn follow(&mut self, from: usize, import: &str, pos: Pos) -> Result<usize, String> {
        if self.active.len() > MAX_IMPORT_DEPTH {
            return Err(too_deep());
        }
        let folder = self.files.files[from].path.parent();
        let path = folder.unwrap_or(Path::new("")).join(import);
        let (path, bytes) =
            (self.import)(&path).map_err(|reason| format!("cannot import `{import}`: {reason}"))?;
        if let Some(index) = self.files.files.iter().position(|file| file.path == path) {
            if self.active.contains(&index) {
                let message = "a file cannot import itself, directly or through other files";
                return Err(message.to_string());
            }
            return Ok(index);
        }
        let importer = Some((from, pos));
        Ok(match decode(&bytes) {
            Ok(text) => self.add(path, text.to_string(), importer),
            Err(error) => {
                let index = self.add(path, String::new(), importer);
                self.mistake(index, error);
                index
            }
        })
    }

    fn mistake(&mut self, file: usize, error: Error) {
        let diagnostic = self.files.diagnostic(file, error);
        self.files.errors.push(diagnostic);
    }
}

pub(crate) fn too_deep() -> String {
    format!("imports lead through more than {MAX_IMPORT_DEPTH} files")
}

/// Finds the paths of all imports, in order.
fn find_imports(stmts: &[ConfigStmt], found: &mut Vec<(String, Pos)>) {
    for stmt in stmts {
        match stmt {
            ConfigStmt::Import(import) => found.push((import.path.clone(), import.pos)),
            ConfigStmt::Block { body, .. } => find_imports(body, found),
            ConfigStmt::Assign { value, .. } => {
                if let ExprKind::Objects(items) = &value.kind {
                    items
                        .iter()
                        .for_each(|item| find_imports(&item.body, found));
                }
            }
            ConfigStmt::Local(_) | ConfigStmt::Function(_) => {}
        }
    }
}
