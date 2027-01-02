//! What a template declares, for editors to describe and suggest.

use crate::assist::{Definition, definitions};
use crate::ast::{ExprKind, Rest, ValueType};
use crate::lexer::{Tok, Token, comments, lex};
use crate::limit::Limit;
use crate::parser::parse_template;
use crate::tree::{NodeKind, ROOT, Tree, template_tree};
use crate::{Pos, Result};
use std::rc::Rc;

/// The fields and shared functions of a template.
#[derive(Debug)]
pub struct Outline {
    pub(crate) root: Shape,
    pub(crate) functions: Vec<Definition>,
}

/// A field, an object or a collection key.
#[derive(Debug)]
pub(crate) struct Shape {
    /// Empty for the child of an open collection that stands for any other key, and
    /// for the item of a list.
    pub name: String,
    /// Where it is declared.
    pub pos: Pos,
    pub comment: Option<String>,
    pub kind: ShapeKind,
}

#[derive(Debug)]
pub(crate) enum ShapeKind {
    Object {
        children: Vec<Shape>,
        collection: bool,
        /// What it accepts besides its declared fields, and where the template says so.
        rest: Option<(Rest, Pos)>,
    },
    /// A list of objects.
    List {
        /// Describes every item.
        item: Box<Shape>,
        optional: bool,
        /// Shortened: `[...]` or `[]`.
        default: Option<&'static str>,
    },
    Value {
        ty: ValueType,
        optional: bool,
        /// As written in the template. `None` for a required or optional field.
        default: Option<String>,
        limit: Option<Rc<Limit>>,
    },
}

impl Outline {
    /// Fails if the template has mistakes other than in its calculations.
    pub fn new(template: &str) -> Result<Outline> {
        let tokens = lex(template)?;
        let ast = parse_template(template)?;
        let source = Source::new(template, &tokens);
        let mut functions = definitions(&source, true);
        functions.retain(|function| function.is_function && !function.local);
        Ok(Outline {
            root: shape(&template_tree(&ast)?, ROOT, &source),
            functions,
        })
    }
}

fn shape(tree: &Tree, id: usize, source: &Source) -> Shape {
    let node = &tree.nodes[id];
    let kind = match &node.kind {
        NodeKind::Object {
            children,
            collection,
            rest,
        } => ShapeKind::Object {
            children: children.iter().map(|&id| shape(tree, id, source)).collect(),
            collection: *collection,
            rest: *rest,
        },
        NodeKind::Value {
            ty,
            optional,
            limit,
            value,
        } => ShapeKind::Value {
            ty: *ty,
            optional: *optional,
            default: value.map(|(_, expr)| source.expression(expr.pos)),
            limit: limit.clone(),
        },
        NodeKind::List {
            optional,
            any: Some(any),
            default,
            ..
        } => ShapeKind::List {
            item: Box::new(shape(tree, *any, source)),
            optional: *optional,
            default: default.map(|expr| match expr.kind {
                ExprKind::Objects(_) => "[...]",
                _ => "[]",
            }),
        },
        // Only a config can cause these, and there is none.
        NodeKind::List { any: None, .. } | NodeKind::Broken => ShapeKind::Object {
            children: Vec::new(),
            collection: false,
            rest: None,
        },
    };
    Shape {
        name: node.name().to_string(),
        pos: node.pos,
        comment: match node.explicit {
            true => source.comment_above(node.pos),
            false => None,
        },
        kind,
    }
}

/// A file's text with its tokens.
pub(crate) struct Source<'a> {
    text: &'a str,
    /// Where each line starts, in bytes.
    lines: Vec<usize>,
    pub tokens: &'a [Token],
}

impl<'a> Source<'a> {
    pub fn new(text: &'a str, tokens: &'a [Token]) -> Self {
        let starts = text.match_indices('\n').map(|(index, _)| index + 1);
        Source {
            text,
            lines: std::iter::once(0).chain(starts).collect(),
            tokens,
        }
    }

    /// The byte at a position, or the end of the text.
    pub fn offset(&self, pos: Pos) -> usize {
        let Some(&start) = self.lines.get(pos.line - 1) else {
            return self.text.len();
        };
        let mut characters = self.text[start..].char_indices();
        let found = characters.nth(pos.col - 1);
        found.map_or(self.text.len(), |(index, _)| start + index)
    }

    /// The text of some tokens, with everything between them.
    pub fn slice(&self, tokens: &[Token]) -> String {
        match (tokens.first(), tokens.last()) {
            (Some(first), Some(last)) => {
                self.text[self.offset(first.pos)..self.offset(last.end)].to_string()
            }
            _ => String::new(),
        }
    }

    /// The text of the comments directly above the line of a position, or directly
    /// before the statement on that line.
    pub fn comment_above(&self, pos: Pos) -> Option<String> {
        let mut pos = pos;
        let index = self.tokens.partition_point(|token| token.pos < pos);
        let mut before = None;
        for token in self.tokens[..index].iter().rev() {
            let ends = matches!(token.tok, Tok::Semi | Tok::LBrace | Tok::RBrace);
            if ends || token.pos.line < pos.line {
                before = Some(token);
                break;
            }
            pos = token.pos;
        }
        let between = &self.text[before.map_or(0, |t| self.offset(t.end))..self.offset(pos)];
        let mut found = comments(between);
        // Comments at the end of the previous statement's line are about that one.
        let blank = between.len() - between.trim_start().len();
        if before.is_some() && !between[..blank].contains('\n') {
            let last = found.iter().position(|(_, after)| after.contains('\n'));
            found.drain(..last.map_or(0, |last| last + 1));
        }
        let mut lines = Vec::new();
        for (comment, after) in found.into_iter().rev() {
            if after.matches('\n').count() > 1 {
                break;
            }
            if let Some(line) = comment.strip_prefix("//") {
                lines.push(line.trim_start_matches('/').trim());
                continue;
            }
            // Other comments are not combined with it.
            if lines.is_empty() {
                lines = block_comment_lines(comment);
                lines.reverse();
            }
            break;
        }
        lines.reverse();
        let text = lines.join("\n").trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    /// The text of the value that contains a position. Values never contain the
    /// tokens around them, so this also finds parentheses at the start.
    fn expression(&self, pos: Pos) -> String {
        let inside = self.tokens.partition_point(|token| token.pos < pos);
        let before = self.tokens[..inside].iter().rposition(|t| t.tok == Tok::Eq);
        let start = before.map_or(0, |index| index + 1);
        self.slice(until_value_end(&self.tokens[start..]))
    }
}

/// The lines of a comment in `/* */`, without the stars that may start each line.
fn block_comment_lines(comment: &str) -> Vec<&str> {
    let text = comment[2..comment.len() - 2].trim_matches('*');
    let mut lines: Vec<&str> = text.lines().map(str::trim).collect();
    let rest = lines.iter().skip(1).filter(|line| !line.is_empty());
    if rest.clone().count() > 0 && rest.clone().all(|line| line.starts_with('*')) {
        for line in lines.iter_mut().skip(1) {
            *line = line.strip_prefix('*').unwrap_or(line).trim();
        }
    }
    lines
}

/// The tokens up to the end of a value.
pub(crate) fn until_value_end(tokens: &[Token]) -> &[Token] {
    let is_word = |index: usize, word: &str| matches!(tokens.get(index).map(|token| &token.tok), Some(Tok::Ident(name)) if name == word);
    // `each` can also be a name, but only after an operator or at the start.
    let after_value = |index: usize| {
        index > 0
            && matches!(
                tokens[index - 1].tok,
                Tok::Ident(_)
                    | Tok::Str(_)
                    | Tok::Int(_)
                    | Tok::Float { .. }
                    | Tok::CurrentKey
                    | Tok::RParen
                    | Tok::RBracket
            )
    };
    let ends = |index: &usize| match &tokens[*index].tok {
        Tok::Semi | Tok::LBrace | Tok::RBrace | Tok::Eof => true,
        Tok::Ident(name) if name == "in" => true,
        Tok::Ident(name) => name == "each" && after_value(*index) && is_word(index + 1, "in"),
        _ => false,
    };
    let end = (0..tokens.len()).find(ends).unwrap_or(tokens.len());
    &tokens[..end]
}
