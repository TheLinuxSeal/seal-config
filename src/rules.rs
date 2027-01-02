//! Flattens a template into a list of rules, each with a full path from the
//! root. Which rules apply to a given field is decided later, in `tree`.

use crate::ast::*;
use crate::{Error, MAX_NESTING, Pos, Result};
use std::collections::BTreeMap;

/// One step of a rule's path.
#[derive(Debug, Clone, Copy)]
pub enum Step<'a> {
    Key(&'a Key),
    /// `[a, b]`
    List(&'a KeyList),
    /// `[*]`, or the key set declaration itself.
    All,
    /// Every item of a list of objects.
    Item,
}

#[derive(Debug)]
pub struct Rule<'a> {
    pub path: Vec<Step<'a>>,
    pub pos: Pos,
    pub kind: RuleKind<'a>,
}

#[derive(Debug)]
pub enum RuleKind<'a> {
    /// The object at `path` is a collection with these keys.
    KeySet(&'a KeyList),
    /// There is an object at `path`.
    Object { declares: bool },
    /// There is a list of objects at `path`.
    Objects { optional: bool },
    /// The object at `path` accepts other fields.
    Rest(Rest),
    /// There is a value at `path`. `ty` is `None` for a plain assignment.
    Value {
        ty: Option<ValueType>,
        optional: bool,
        default: Option<&'a Expr>,
        limit: Option<&'a Limit>,
    },
}

impl Rule<'_> {
    /// Whether this rule declares its path, rather than referring to it.
    pub fn declares(&self) -> bool {
        match &self.kind {
            RuleKind::KeySet(_) | RuleKind::Objects { .. } | RuleKind::Rest(_) => true,
            RuleKind::Object { declares } => *declares,
            RuleKind::Value { ty, .. } => ty.is_some(),
        }
    }
}

pub fn collect<'a>(stmts: &'a [TemplateStmt], defs: &Definitions<'a>) -> Result<Vec<Rule<'a>>> {
    let mut collector = Collector::default();
    collector.stmts(stmts, &[])?;
    for rule in &collector.rules {
        if let Some(Step::Key(key)) = rule.path.first()
            && let Some(local) = defs.locals.get(key.name.as_str())
        {
            let message = format!("`{}` is both a local and a field", key.name);
            return Err(Error::new(key.pos.max(local.name.pos), message));
        }
    }
    Ok(collector.rules)
}

/// The local variables and the functions of one file.
#[derive(Debug, Default)]
pub struct Definitions<'a> {
    pub locals: BTreeMap<&'a str, &'a Local>,
    pub functions: BTreeMap<&'a str, &'a Function>,
}

impl<'a> Definitions<'a> {
    pub fn of_template(stmts: &'a [TemplateStmt]) -> Result<Self> {
        let mut defs = Self::default();
        for stmt in stmts {
            match &stmt.kind {
                TemplateStmtKind::Local(local) => defs.add_local(local)?,
                TemplateStmtKind::Function(function) => defs.add_function(function)?,
                _ => {}
            }
        }
        Ok(defs)
    }

    pub fn of_config(stmts: &'a [ConfigStmt]) -> Result<Self> {
        let mut defs = Self::default();
        for stmt in stmts {
            match stmt {
                ConfigStmt::Local(local) => defs.add_local(local)?,
                ConfigStmt::Function(function) => defs.add_function(function)?,
                _ => {}
            }
        }
        Ok(defs)
    }

    fn add_local(&mut self, local: &'a Local) -> Result<()> {
        let Key { name, pos } = &local.name;
        if let Some(first) = self.locals.insert(name, local) {
            let message = format!("local `{name}` is already set at {}", first.name.pos);
            return Err(Error::new(*pos, message));
        }
        Ok(())
    }

    fn add_function(&mut self, function: &'a Function) -> Result<()> {
        let Key { name, pos } = &function.name;
        if let Some(first) = self.functions.insert(name, function) {
            let message = format!("function `{name}` is already defined at {}", first.name.pos);
            return Err(Error::new(*pos, message));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Collector<'a> {
    rules: Vec<Rule<'a>>,
}

impl<'a> Collector<'a> {
    fn stmts(&mut self, stmts: &'a [TemplateStmt], prefix: &[Step<'a>]) -> Result<()> {
        for stmt in stmts {
            let pos = stmt.pos;
            match &stmt.kind {
                TemplateStmtKind::Local(_) | TemplateStmtKind::Function(_) => {}
                TemplateStmtKind::Field {
                    ty,
                    optional,
                    path,
                    default,
                    limit,
                } => {
                    let path = self.declare(prefix, path)?;
                    let kind = RuleKind::Value {
                        ty: Some(*ty),
                        optional: *optional,
                        default: default.as_ref(),
                        limit: limit.as_ref(),
                    };
                    self.rules.push(Rule { path, pos, kind });
                }
                TemplateStmtKind::Object { path, body } => {
                    let path = self.declare(prefix, path)?;
                    self.object(path, pos, true, body)?;
                }
                TemplateStmtKind::Objects {
                    optional,
                    path,
                    body,
                } => {
                    let position = path.pos;
                    let mut path = self.declare(prefix, path)?;
                    let optional = *optional;
                    let kind = RuleKind::Objects { optional };
                    self.rules.push(Rule {
                        path: path.clone(),
                        pos,
                        kind,
                    });
                    path.push(Step::Item);
                    check_depth(path.len(), position)?;
                    self.object(path, pos, true, body)?;
                }
                TemplateStmtKind::Rest { path, rest } => {
                    let path = match path {
                        Some(path) => join(prefix, path)?,
                        None => prefix.to_vec(),
                    };
                    let kind = RuleKind::Rest(*rest);
                    self.rules.push(Rule { path, pos, kind });
                }
                TemplateStmtKind::Assign { path, value } => {
                    let path = join(prefix, path)?;
                    let kind = RuleKind::Value {
                        ty: None,
                        optional: false,
                        default: Some(value),
                        limit: None,
                    };
                    self.rules.push(Rule { path, pos, kind });
                }
                TemplateStmtKind::Block { path, body } => {
                    let path = join(prefix, path)?;
                    self.object(path, pos, false, body)?;
                }
            }
        }
        Ok(())
    }

    fn object(
        &mut self,
        path: Vec<Step<'a>>,
        pos: Pos,
        declares: bool,
        body: &'a [TemplateStmt],
    ) -> Result<()> {
        self.rules.push(Rule {
            path: path.clone(),
            pos,
            kind: RuleKind::Object { declares },
        });
        self.stmts(body, &path)
    }

    /// Resolves the path of a typed statement. If it ends in brackets, it also
    /// declares a key set, and the statement then applies to every key.
    fn declare(&mut self, prefix: &[Step<'a>], path: &'a Path) -> Result<Vec<Step<'a>>> {
        let mut steps = join(prefix, path)?;
        if let Some(Segment::List(list)) = path.segments.last() {
            steps.pop();
            self.rules.push(Rule {
                path: steps.clone(),
                pos: list.pos,
                kind: RuleKind::KeySet(list),
            });
            steps.push(Step::All);
        }
        Ok(steps)
    }
}

fn join<'a>(prefix: &[Step<'a>], path: &'a Path) -> Result<Vec<Step<'a>>> {
    check_depth(prefix.len() + path.segments.len(), path.pos)?;
    let mut steps = prefix.to_vec();
    steps.extend(path.segments.iter().map(|segment| match segment {
        Segment::Key(key) => Step::Key(key),
        Segment::List(list) if list.star => Step::All,
        Segment::List(list) => Step::List(list),
    }));
    Ok(steps)
}

/// Dotted paths nest objects without nesting braces, so they need this check.
pub fn check_depth(depth: usize, pos: Pos) -> Result<()> {
    if depth > MAX_NESTING {
        let message = format!("objects are nested more than {MAX_NESTING} levels deep");
        return Err(Error::new(pos, message));
    }
    Ok(())
}
