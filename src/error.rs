use std::fmt;

/// A position in a source file. Lines and columns start at 1; columns count
/// characters, not bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub const START: Pos = Pos { line: 1, col: 1 };

    pub(crate) fn advance(&mut self, c: char) {
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
    }
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub message: String,
}

impl Error {
    pub(crate) fn new(pos: Pos, message: impl Into<String>) -> Self {
        Error {
            pos,
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.pos, self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// The file an error is in, when both a template and a config are involved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    Template,
    /// An index into [`ConfigFiles::files`](crate::ConfigFiles::files). The config
    /// itself is 0, and the others are imported.
    Config(usize),
}

impl Source {
    pub(crate) fn error(self, error: Error) -> Diagnostic {
        Diagnostic {
            source: self,
            error,
            notes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub source: Source,
    pub error: Error,
    /// Places in the config that led to this error.
    pub notes: Vec<Note>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Which file of the config it is in, as in [`Source::Config`].
    pub file: usize,
    pub error: Error,
}

impl Note {
    pub(crate) fn imported(file: usize, pos: Pos) -> Self {
        let error = Error::new(pos, "imported here");
        Note { file, error }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Source::Template => f.write_str("template"),
            Source::Config(0) => f.write_str("config"),
            Source::Config(file) => write!(f, "import {file}"),
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}", self.source, self.error)?;
        for note in &self.notes {
            write!(f, "\n  note: {}:{}", Source::Config(note.file), note.error)?;
        }
        Ok(())
    }
}

/// Which file a statement is in and, for an imported file, which of its imports this
/// is about: a file that is imported in several places means something else in each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Origin {
    Template,
    /// An index into the units of `config::Merging`.
    Config(usize),
}

impl Origin {
    pub fn at(self, pos: Pos) -> Place {
        Place { origin: self, pos }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    pub origin: Origin,
    pub pos: Pos,
}

impl Place {
    pub fn mistake(self, message: impl Into<String>) -> Mistake {
        Mistake {
            origin: self.origin,
            error: Error::new(self.pos, message),
            notes: Vec::new(),
        }
    }
}

/// An error before it is known how to show its origin.
#[derive(Debug, Clone)]
pub(crate) struct Mistake {
    pub origin: Origin,
    pub error: Error,
    pub notes: Vec<(Origin, Error)>,
}
