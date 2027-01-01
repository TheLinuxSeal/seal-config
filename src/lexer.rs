use crate::{Error, Pos, Result};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// An identifier or reserved word; the parser tells them apart.
    Ident(String),
    Str(String),
    Int(i128),
    Float {
        value: f64,
        single: f32,
    },
    /// `$key`
    CurrentKey,
    Semi,
    Eq,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    LParen,
    RParen,
    Comma,
    Dot,
    DotDot,
    Plus,
    Minus,
    Star,
    /// In `[**]`.
    StarStar,
    Slash,
    /// After the type of an optional field.
    Question,
    Eof,
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let symbol = match self {
            Tok::Ident(name) => return write!(f, "`{name}`"),
            Tok::Str(_) => return f.write_str("a string"),
            Tok::Int(_) | Tok::Float { .. } => return f.write_str("a number"),
            Tok::Eof => return f.write_str("end of file"),
            Tok::CurrentKey => "$key",
            Tok::Semi => ";",
            Tok::Eq => "=",
            Tok::LBrace => "{",
            Tok::RBrace => "}",
            Tok::LBracket => "[",
            Tok::RBracket => "]",
            Tok::LParen => "(",
            Tok::RParen => ")",
            Tok::Comma => ",",
            Tok::Dot => ".",
            Tok::DotDot => "..",
            Tok::Plus => "+",
            Tok::Minus => "-",
            Tok::Star => "*",
            Tok::StarStar => "**",
            Tok::Slash => "/",
            Tok::Question => "?",
        };
        write!(f, "`{symbol}`")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
    /// Just past the last character.
    pub end: Pos,
}

/// Splits a source file into tokens. The last token is always `Eof`.
pub fn lex(src: &str) -> Result<Vec<Token>> {
    let mut lexer = Lexer {
        rest: src,
        pos: Pos::START,
    };
    let mut tokens = Vec::new();
    loop {
        lexer.skip_blank()?;
        let pos = lexer.pos;
        let tok = lexer.token()?;
        let done = tok == Tok::Eof;
        tokens.push(Token {
            tok,
            pos,
            end: lexer.pos,
        });
        if done {
            return Ok(tokens);
        }
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether a key can be written without quotes, ignoring reserved words.
pub fn is_ident(s: &str) -> bool {
    s.starts_with(is_ident_start) && s.chars().all(is_ident_char)
}

/// Finds the comments in the text between two tokens. Each comes with the blank text
/// after it.
pub fn comments(between: &str) -> Vec<(&str, &str)> {
    let mut lexer = Lexer {
        rest: between,
        pos: Pos::START,
    };
    let mut found = Vec::new();
    lexer.take_while(char::is_whitespace);
    while let Ok(Some(comment)) = lexer.comment() {
        found.push((comment, lexer.take_while(char::is_whitespace)));
    }
    found
}

struct Lexer<'a> {
    rest: &'a str,
    pos: Pos,
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn peek_second(&self) -> Option<char> {
        self.rest.chars().nth(1)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.rest = &self.rest[c.len_utf8()..];
        self.pos.advance(c);
        Some(c)
    }

    fn take_while(&mut self, accept: impl Fn(char) -> bool) -> &'a str {
        let start = self.rest;
        while self.peek().is_some_and(&accept) {
            self.bump();
        }
        &start[..start.len() - self.rest.len()]
    }

    fn skip_blank(&mut self) -> Result<()> {
        loop {
            self.take_while(char::is_whitespace);
            if self.comment()?.is_none() {
                return Ok(());
            }
        }
    }

    /// Reads a comment, if one starts here. Returns all of its text.
    fn comment(&mut self) -> Result<Option<&'a str>> {
        let (start, pos) = (self.rest, self.pos);
        if start.starts_with("//") {
            return Ok(Some(self.take_while(|c| c != '\n')));
        }
        if !start.starts_with("/*") {
            return Ok(None);
        }
        let Some(length) = start[2..].find("*/") else {
            return Err(Error::new(pos, "comment is missing its closing `*/`"));
        };
        let text = &start[..length + 4];
        while start.len() - self.rest.len() < text.len() {
            self.bump();
        }
        Ok(Some(text))
    }

    fn token(&mut self) -> Result<Tok> {
        let pos = self.pos;
        let Some(c) = self.peek() else {
            return Ok(Tok::Eof);
        };
        if is_ident_start(c) {
            return Ok(Tok::Ident(self.take_while(is_ident_char).to_string()));
        }
        if c.is_ascii_digit() {
            return self.number();
        }
        self.bump();
        Ok(match c {
            '"' => return self.string(pos),
            '$' => {
                if self.take_while(is_ident_char) != "key" {
                    return Err(Error::new(pos, "the only `$` name is `$key`"));
                }
                Tok::CurrentKey
            }
            '.' if self.peek() == Some('.') => {
                self.bump();
                Tok::DotDot
            }
            '.' => Tok::Dot,
            ';' => Tok::Semi,
            '=' => Tok::Eq,
            '{' => Tok::LBrace,
            '}' => Tok::RBrace,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            ',' => Tok::Comma,
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '*' if self.peek() == Some('*') => {
                self.bump();
                Tok::StarStar
            }
            '*' => Tok::Star,
            '/' => Tok::Slash,
            '?' => Tok::Question,
            _ => return Err(Error::new(pos, format!("unexpected character {c:?}"))),
        })
    }

    fn number(&mut self) -> Result<Tok> {
        let pos = self.pos;
        let invalid = || Error::new(pos, "invalid number");
        let too_large = || Error::new(pos, "number is too large");
        let start = self.rest;

        if start.starts_with("0x") {
            self.bump();
            self.bump();
            let digits = self.take_while(is_ident_char);
            if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            return i128::from_str_radix(digits, 16)
                .map(Tok::Int)
                .map_err(|_| too_large());
        }

        let whole = self.take_while(|c| c.is_ascii_digit());
        if whole.len() > 1 && whole.starts_with('0') {
            return Err(Error::new(pos, "numbers cannot have extra leading zeros"));
        }
        let mut float = false;
        // `0..3` is a range, so a `.` only belongs to the number before a digit.
        if self.peek() == Some('.') && self.peek_second().is_some_and(|c| c.is_ascii_digit()) {
            float = true;
            self.bump();
            self.take_while(|c| c.is_ascii_digit());
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            float = true;
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            if self.take_while(|c| c.is_ascii_digit()).is_empty() {
                return Err(invalid());
            }
        }
        if self.peek().is_some_and(is_ident_char) {
            return Err(invalid());
        }

        let text = &start[..start.len() - self.rest.len()];
        if float {
            let value: f64 = text.parse().map_err(|_| invalid())?;
            if !value.is_finite() {
                return Err(too_large());
            }
            let single = text.parse().map_err(|_| invalid())?;
            Ok(Tok::Float { value, single })
        } else {
            text.parse().map(Tok::Int).map_err(|_| too_large())
        }
    }

    /// Reads the rest of a string whose opening quote was at `start`.
    fn string(&mut self, start: Pos) -> Result<Tok> {
        let mut out = String::new();
        loop {
            let pos = self.pos;
            match self.bump() {
                None | Some('\n' | '\r') => {
                    return Err(Error::new(start, "string is missing its closing `\"`"));
                }
                Some('"') => return Ok(Tok::Str(out)),
                Some('\\') => out.push(self.escape(pos)?),
                Some(c) => out.push(c),
            }
        }
    }

    fn escape(&mut self, pos: Pos) -> Result<char> {
        Ok(match self.bump() {
            Some('"') => '"',
            Some('\\') => '\\',
            Some('n') => '\n',
            Some('r') => '\r',
            Some('t') => '\t',
            Some('u') => {
                let invalid = || Error::new(pos, "invalid unicode escape; expected `\\u{HEX}`");
                if self.bump() != Some('{') {
                    return Err(invalid());
                }
                let digits = self.take_while(|c| c.is_ascii_hexdigit());
                if self.bump() != Some('}') {
                    return Err(invalid());
                }
                u32::from_str_radix(digits, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(invalid)?
            }
            _ => {
                return Err(Error::new(
                    pos,
                    r#"unknown escape; use \", \\, \n, \r, \t or \u{HEX}"#,
                ));
            }
        })
    }
}
