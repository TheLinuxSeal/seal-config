//! Merges a config's statements into a tree, expanding key lists. Nothing here
//! looks at the template.

use crate::ast::*;
use crate::parser::{Part, show_path};
use crate::rules::check_depth;
use crate::{Error, MAX_FIELDS, Pos, Result};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

pub type Children<'a> = BTreeMap<&'a str, ConfigNode<'a>>;

#[derive(Debug)]
pub struct ConfigNode<'a> {
    /// Where the config first mentions this key.
    pub pos: Pos,
    /// Set if the key was ever selected with brackets.
    pub list_pos: Option<Pos>,
    pub kind: ConfigKind<'a>,
}

#[derive(Debug)]
pub enum ConfigKind<'a> {
    Value(&'a Expr),
    Object(Children<'a>),
}

/// Merges a config, or one item of a list of objects at `path`. Mistakes are added
/// to `errors`; an `Err` means that the config is too large or too deep to
/// continue. `count` is the number of fields set so far.
pub fn merge<'a>(
    stmts: &'a [ConfigStmt],
    path: &[Part<'a>],
    count: &mut usize,
    errors: &mut Vec<Error>,
) -> Result<Children<'a>> {
    let mut root = Children::new();
    let mut merger = Merger {
        path: path.to_vec(),
        count,
        errors,
    };
    merger.stmts(&mut root, stmts)?;
    Ok(root)
}

#[derive(Clone, Copy)]
enum Content<'a> {
    Value(&'a Expr),
    Body(&'a [ConfigStmt]),
}

struct Merger<'a, 'e> {
    path: Vec<Part<'a>>,
    count: &'e mut usize,
    errors: &'e mut Vec<Error>,
}

impl<'a> Merger<'a, '_> {
    fn stmts(&mut self, into: &mut Children<'a>, stmts: &'a [ConfigStmt]) -> Result<()> {
        for stmt in stmts {
            let (path, content) = match stmt {
                ConfigStmt::Local(_) | ConfigStmt::Function(_) => continue,
                ConfigStmt::Assign { path, value } => (path, Content::Value(value)),
                ConfigStmt::Block { path, body } => (path, Content::Body(body)),
            };
            check_depth(self.path.len() + path.segments.len(), path.pos)?;
            self.insert(into, &path.segments, content)?;
        }
        Ok(())
    }

    fn insert(
        &mut self,
        into: &mut Children<'a>,
        segments: &'a [Segment],
        content: Content<'a>,
    ) -> Result<()> {
        let Some((segment, rest)) = segments.split_first() else {
            return Ok(());
        };
        let (keys, list_pos) = match segment {
            Segment::Key(key) => (std::slice::from_ref(key), None),
            Segment::List(list) => (list.keys.as_slice(), Some(list.pos)),
        };
        for key in keys {
            *self.count += 1;
            if *self.count > MAX_FIELDS {
                let message = format!("config sets more than {MAX_FIELDS} fields");
                return Err(Error::new(key.pos, message));
            }
            self.path.push(Part::Key(&key.name));
            self.insert_key(into, key, list_pos, rest, content)?;
            self.path.pop();
        }
        Ok(())
    }

    fn insert_key(
        &mut self,
        into: &mut Children<'a>,
        key: &'a Key,
        list_pos: Option<Pos>,
        rest: &'a [Segment],
        content: Content<'a>,
    ) -> Result<()> {
        let value = match content {
            Content::Value(value) if rest.is_empty() => Some(value),
            _ => None,
        };
        let node = match into.entry(&key.name) {
            Entry::Vacant(entry) => entry.insert(ConfigNode {
                pos: key.pos,
                list_pos,
                kind: match value {
                    Some(value) => ConfigKind::Value(value),
                    None => ConfigKind::Object(Children::new()),
                },
            }),
            Entry::Occupied(entry) => {
                let node = entry.into_mut();
                node.list_pos = node.list_pos.or(list_pos);
                let problem = match (&node.kind, value) {
                    (ConfigKind::Object(_), None) => None,
                    (ConfigKind::Value(_), Some(_)) => Some("is already set at"),
                    _ => Some("is used as both a value and an object; see"),
                };
                if let Some(problem) = problem {
                    let path = show_path(&self.path);
                    let message = format!("`{path}` {problem} {}", node.pos);
                    self.errors.push(Error::new(key.pos, message));
                    return Ok(());
                }
                node
            }
        };
        let ConfigKind::Object(children) = &mut node.kind else {
            return Ok(());
        };
        match content {
            Content::Body(body) if rest.is_empty() => self.stmts(children, body),
            _ => self.insert(children, rest, content),
        }
    }
}
