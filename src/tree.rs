//! Builds the tree of fields that a template and a config describe together.
//!
//! The same code runs twice. The first pass checks the template alone. For an
//! open collection it builds every listed key, every other key that the
//! template names, and one placeholder key (`""`, which no file can contain)
//! for all the rest. Those are all the ways rules can combine, so a template
//! that passes is valid for any config. The second pass applies the config.

use crate::ast::*;
use crate::config::{Children, ConfigKind, ConfigNode, Merging, Scopes, Unit};
use crate::error::{Origin, Place};
use crate::eval::evaluate;
use crate::parser::{Part, show_key, show_path};
use crate::rules::{Definitions, Rule, RuleKind, Step, collect};
use crate::types::{Data, Val, convert_number};
use crate::{ConfigFiles, Diagnostic, Error, Fields, MAX_FIELDS, Pos, Result, Source};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// The final result: every field with its value, in output order.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Object(Fields),
    /// A list of objects.
    List(Vec<Fields>),
    Value(Data),
}

/// The tree while it is being built and evaluated. Nodes refer to each other by
/// index, and parents always come before their children.
#[derive(Debug, Default)]
pub struct Tree<'a> {
    pub nodes: Vec<TreeNode<'a>>,
    index: HashMap<(usize, &'a str), usize>,
}

pub const ROOT: usize = 0;

#[derive(Debug)]
pub struct TreeNode<'a> {
    /// Its last step from the root.
    pub part: Part<'a>,
    pub parent: Option<usize>,
    /// Whether this is a collection key that the template does not list, or a field that
    /// it does not declare.
    pub optional: bool,
    /// Where the template declares it.
    pub pos: Pos,
    /// Whether it has a declaration of its own there, unlike `video` in
    /// `u8 video.fps;`.
    pub explicit: bool,
    pub kind: NodeKind<'a>,
}

#[derive(Debug)]
pub enum NodeKind<'a> {
    Object {
        children: Vec<usize>,
        collection: bool,
        /// What it accepts besides the fields that the template declares, and where the
        /// template says so.
        rest: Option<(Rest, Pos)>,
    },
    Value {
        ty: ValueType,
        /// Whether it may be left without a value.
        optional: bool,
        range: Option<(Val, Val)>,
        /// The config's value, or else the most specific default. `None` for an
        /// optional field that is not set, and for a required field when checking a
        /// template alone.
        value: Option<(Origin, &'a Expr)>,
    },
    /// A list of objects.
    List {
        /// Whether it may be left without a value.
        optional: bool,
        /// `None` if nothing sets the list.
        items: Option<Vec<usize>>,
        /// Which file sets the list, if one does.
        origin: Origin,
        /// The template's default, if it has one.
        default: Option<&'a Expr>,
        /// Stands for any item, when checking a template alone.
        any: Option<usize>,
    },
    /// The config made a mistake here that has already been reported.
    Broken,
}

impl<'a> TreeNode<'a> {
    /// Its key. Empty for an item of a list.
    pub fn name(&self) -> &'a str {
        match self.part {
            Part::Key(name) => name,
            Part::Item(_) => "",
        }
    }
}

impl<'a> Tree<'a> {
    fn add(&mut self, part: Part<'a>, parent: Option<usize>, optional: bool) -> usize {
        let id = self.nodes.len();
        self.nodes.push(TreeNode {
            part,
            parent,
            optional,
            pos: Pos::START,
            explicit: false,
            kind: NodeKind::Broken,
        });
        if let (Some(parent), Part::Key(name)) = (parent, part) {
            self.index.insert((parent, name), id);
        }
        id
    }

    pub fn child(&self, id: usize, name: &'a str) -> Option<usize> {
        self.index.get(&(id, name)).copied()
    }

    /// The child of a node that a step leads to, if there is one.
    pub fn step(&self, id: usize, part: Part<'a>) -> Option<usize> {
        match part {
            Part::Key(name) => self.child(id, name),
            Part::Item(index) => match &self.nodes[id].kind {
                NodeKind::List { items, .. } => items.as_ref()?.get(index?).copied(),
                _ => None,
            },
        }
    }

    pub fn is_collection(&self, id: usize) -> bool {
        matches!(
            self.nodes[id].kind,
            NodeKind::Object {
                collection: true,
                ..
            }
        )
    }

    /// Whether this is an optional field without a value.
    pub fn is_unset(&self, id: usize) -> bool {
        matches!(
            self.nodes[id].kind,
            NodeKind::Value {
                optional: true,
                value: None,
                ..
            } | NodeKind::List {
                optional: true,
                items: None,
                ..
            }
        )
    }

    /// The node's path, as text.
    pub fn show(&self, mut id: usize) -> String {
        let mut path = Vec::new();
        while let Some(parent) = self.nodes[id].parent {
            path.push(self.nodes[id].part);
            id = parent;
        }
        path.reverse();
        show_path(&path)
    }

    /// Combines the tree with its values. `None` if any value is missing, which
    /// cannot happen once evaluation has succeeded.
    fn finish(&self, id: usize, values: &[Option<Val>]) -> Option<Node> {
        Some(match &self.nodes[id].kind {
            NodeKind::Object { children, .. } => Node::Object(self.fields(children, values)?),
            NodeKind::List { items, .. } => {
                let item = |&id: &usize| match &self.nodes[id].kind {
                    NodeKind::Object { children, .. } => self.fields(children, values),
                    _ => None,
                };
                Node::List(items.as_ref()?.iter().map(item).collect::<Option<_>>()?)
            }
            NodeKind::Value { ty, .. } => Node::Value(values[id].as_ref()?.data(*ty)?),
            NodeKind::Broken => return None,
        })
    }

    /// Describes which file of the config sets each value, in the shape of the result.
    /// Leaves out the values that the template sets.
    fn origins(&self, children: &[usize], units: &[Unit]) -> Fields {
        let file = |origin| match origin {
            Origin::Template => None,
            Origin::Config(unit) => Some(Node::Value(Data::Int(units[unit].file as i128))),
        };
        let mut fields = Vec::new();
        for &child in children {
            let node = match &self.nodes[child].kind {
                NodeKind::Object { children, .. } => {
                    Some(Node::Object(self.origins(children, units)))
                }
                NodeKind::Value { value, .. } => value.and_then(|(origin, _)| file(origin)),
                NodeKind::List { items, origin, .. } => file(*origin).map(|file| {
                    let items = items
                        .iter()
                        .flatten()
                        .map(|&item| match &self.nodes[item].kind {
                            NodeKind::Object { children, .. } => self.origins(children, units),
                            _ => Vec::new(),
                        });
                    let items = Node::List(items.collect());
                    Node::Object(vec![("file".into(), file), ("items".into(), items)])
                }),
                NodeKind::Broken => None,
            };
            if let Some(node) = node {
                fields.push((self.nodes[child].name().to_string(), node));
            }
        }
        fields
    }

    fn fields(&self, children: &[usize], values: &[Option<Val>]) -> Option<Fields> {
        let mut fields = Vec::new();
        for &child in children {
            if !self.is_unset(child) {
                let name = self.nodes[child].name().to_string();
                fields.push((name, self.finish(child, values)?));
            }
        }
        Some(fields)
    }
}

/// Checks a template alone. Reports only the first error.
pub fn check_template(template: &[TemplateStmt]) -> Result<()> {
    check_rules(template).map(|_| ())
}

/// Builds the tree of a template alone, without evaluating anything.
pub fn template_tree(template: &[TemplateStmt]) -> Result<Tree<'_>> {
    let defs = Definitions::of_template(template)?;
    build_alone(&collect(template, &defs)?)
}

fn build_alone<'a>(rules: &[Rule<'a>]) -> Result<Tree<'a>> {
    let mut merging = Merging::new(&[]);
    let tree = build(rules, None, &mut merging)?;
    // These can only be in the items of a default.
    match merging
        .mistakes
        .into_iter()
        .map(|e| e.error)
        .min_by_key(|e| e.pos)
    {
        Some(first) => Err(first),
        None => Ok(tree),
    }
}

fn check_rules(template: &[TemplateStmt]) -> Result<(Definitions<'_>, Vec<Rule<'_>>)> {
    let defs = Definitions::of_template(template)?;
    let rules = collect(template, &defs)?;
    let tree = build_alone(&rules)?;
    match evaluate(&tree, &defs, None) {
        Ok(_) => Ok((defs, rules)),
        Err(errors) => match errors.into_iter().map(|e| e.error).min_by_key(|e| e.pos) {
            Some(first) => Err(first),
            None => Ok((defs, rules)),
        },
    }
}

/// Applies a config to a template and evaluates everything. Reports every
/// mistake in the config, but only the first in the template.
pub fn resolve(
    template: &[TemplateStmt],
    config: &ConfigFiles,
) -> std::result::Result<Node, Vec<Diagnostic>> {
    resolve_with_origins(template, config).map(|(root, _)| root)
}

/// Like `resolve`, and also describes which file of the config sets each value: an index
/// into its files, in the shape of the result. Lists of objects become
/// `{ file; items; }`. Leaves out the values that the template sets.
pub fn resolve_with_origins(
    template: &[TemplateStmt],
    config: &ConfigFiles,
) -> std::result::Result<(Node, Node), Vec<Diagnostic>> {
    let template_error = |e| vec![Source::Template.error(e)];

    let (template_defs, rules) = check_rules(template).map_err(template_error)?;
    if !config.errors().is_empty() {
        return Err(config.errors().to_vec());
    }
    let (mut defs, mut errors) = (Vec::new(), Vec::new());
    for (index, file) in config.files().iter().enumerate() {
        match Definitions::of_config(&file.stmts) {
            Ok(found) => defs.push(found),
            Err(error) => errors.push(config.diagnostic(index, error)),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut merging = Merging::new(config.files());
    let children = match merging.config() {
        Ok(children) => children,
        Err(mistake) => return Err(vec![merging.diagnostic(mistake)]),
    };
    let root = ConfigNode {
        place: Origin::Config(0).at(Pos::START),
        list: None,
        kind: ConfigKind::Object(children),
    };
    let tree = build(&rules, Some(&root), &mut merging).map_err(template_error)?;
    let scopes = Scopes {
        files: &defs,
        units: &merging.units,
        homes: &merging.homes,
    };
    let values = evaluate(&tree, &template_defs, Some(&scopes));

    let mut mistakes = std::mem::take(&mut merging.mistakes);
    match values {
        Ok(values) if mistakes.is_empty() => {
            let Some(root) = tree.finish(ROOT, &values) else {
                let error = Error::new(Pos::START, "internal error: a value is missing");
                return Err(vec![Source::Config(0).error(error)]);
            };
            let origins = match &tree.nodes[ROOT].kind {
                NodeKind::Object { children, .. } => tree.origins(children, &merging.units),
                _ => Vec::new(),
            };
            return Ok((root, Node::Object(origins)));
        }
        Ok(_) => {}
        Err(more) => mistakes.extend(more),
    }
    errors.extend(mistakes.into_iter().map(|m| merging.diagnostic(m)));
    errors.sort_by_key(|e| (e.source, e.error.pos));
    errors.dedup();
    // A mistake in a file that is imported in several places needs to be fixed only once.
    let mut seen = HashSet::new();
    errors.retain(|e| match e.source {
        Source::Template | Source::Config(0) => true,
        Source::Config(file) => seen.insert((file, e.error.pos, e.error.message.clone())),
    });
    Err(errors)
}

/// `config` is `None` when checking the template alone. Mistakes in the config,
/// and in the items of a template's lists, are added to `merging`; an `Err` is any
/// other mistake in the template.
fn build<'a>(
    rules: &[Rule<'a>],
    config: Option<&ConfigNode<'a>>,
    merging: &mut Merging<'a>,
) -> Result<Tree<'a>> {
    let active = rules.iter().map(|rule| Active {
        rule,
        rank: Vec::new(),
    });
    let mut builder = Builder {
        applying: config.is_some(),
        path: Vec::new(),
        tree: Tree::default(),
        merging,
    };
    let context = Context {
        place: Origin::Template.at(Pos::START),
        new_key: None,
    };
    let root = builder.tree.add(Part::Key(""), None, false);
    builder.tree.nodes[root].kind = builder.node(root, active.collect(), config, context)?;
    Ok(builder.tree)
}

/// A rule whose path matches the current node, or leads below it.
#[derive(Clone)]
struct Active<'a, 'r> {
    rule: &'r Rule<'a>,
    /// How specifically the rule matched at each collection on the way here:
    /// 2 for a key, 1 for a key list, 0 for every key.
    rank: Vec<u8>,
}

impl Active<'_, '_> {
    /// At least as specific at every level, and more specific at one.
    fn beats(&self, other: &Self) -> bool {
        self.rank != other.rank && self.rank.iter().zip(&other.rank).all(|(a, b)| a >= b)
    }
}

/// Where to report a missing field.
#[derive(Clone, Copy)]
struct Context {
    /// The nearest enclosing object that the config mentions.
    place: Place,
    /// Path length and position of the nearest key added by the config.
    new_key: Option<(usize, Place)>,
}

/// What the blocks in a list of type `any` accept.
const ANYTHING: Rest = Rest {
    ty: ValueType {
        scalar: Scalar::Any,
        list: false,
    },
    deep: true,
};

struct Builder<'a, 'e> {
    /// Whether the fields being built must have values, unlike when checking a
    /// template alone.
    applying: bool,
    path: Vec<Part<'a>>,
    tree: Tree<'a>,
    merging: &'e mut Merging<'a>,
}

impl<'a> Builder<'a, '_> {
    fn node(
        &mut self,
        id: usize,
        rules: Vec<Active<'a, '_>>,
        config: Option<&ConfigNode<'a>>,
        mut context: Context,
    ) -> Result<NodeKind<'a>> {
        let depth = self.path.len();
        let first_pos = rules.first().map_or(Pos::START, |active| active.rule.pos);
        if self.tree.nodes.len() > MAX_FIELDS {
            let message = format!("template expands to more than {MAX_FIELDS} fields");
            return Err(Error::new(first_pos, message));
        }
        if depth > 0 && !rules.iter().any(|active| active.rule.declares()) {
            let message = format!("`{}` is not declared", self.show());
            return Err(Error::new(first_pos, message));
        }

        let is_list = |active: &&Active| {
            active.rule.path.len() == depth && matches!(active.rule.kind, RuleKind::Objects { .. })
        };
        if let Some(list) = rules.iter().find(is_list) {
            let first = list.rule;
            return self.objects(id, &rules, first, config, context);
        }

        let is_value = |active: &&Active| {
            active.rule.path.len() == depth && matches!(active.rule.kind, RuleKind::Value { .. })
        };
        let value = rules.iter().find(is_value);
        let object = rules.iter().find(|active| !is_value(active));
        if let (Some(value), Some(object)) = (value, object) {
            let pos = value.rule.pos.max(object.rule.pos);
            let message = format!("`{}` is used as both a value and an object", self.show());
            return Err(Error::new(pos, message));
        }

        if let Some(config) = config {
            context.place = config.place;
        }
        if value.is_some() {
            return self.value(id, &rules, config, context);
        }
        let empty = Children::new();
        let children = match config.map(|config| (&config.kind, config.place)) {
            None => &empty,
            Some((ConfigKind::Object(children), _)) => children,
            Some((ConfigKind::Value(_), place)) => {
                self.mistake(
                    place,
                    format!("`{}` is an object, not a value", self.show()),
                );
                return Ok(NodeKind::Broken);
            }
        };
        let key_set = rules.iter().find_map(|active| match active.rule.kind {
            RuleKind::KeySet(list) if active.rule.path.len() == depth => Some(list),
            _ => None,
        });
        let collection = key_set.is_some();
        let rest = self.rest(&rules, key_set)?;
        let children = match key_set {
            Some(key_set) => self.collection(id, &rules, key_set, children, context)?,
            None => self.object(id, rules, rest.map(|(rest, _)| rest), children, context)?,
        };
        Ok(NodeKind::Object {
            children,
            collection,
            rest,
        })
    }

    /// What the object here accepts besides its declared fields.
    fn rest(&self, rules: &[Active], key_set: Option<&KeyList>) -> Result<Option<(Rest, Pos)>> {
        let mut found: Option<(Rest, Pos)> = None;
        for active in rules {
            let RuleKind::Rest(new) = active.rule.kind else {
                continue;
            };
            if active.rule.path.len() != self.path.len() {
                continue;
            }
            let pos = active.rule.pos;
            if let Some(key_set) = key_set {
                let path = self.show();
                let message = format!("`{path}` already has a key set at {}", key_set.pos);
                return Err(Error::new(pos, message));
            }
            match found {
                Some((old, at)) if old != new => {
                    let message = match self.path.is_empty() {
                        true => format!("the top level already has `{old}` at {at}"),
                        false => format!("`{}` already has `{old}` at {at}", self.show()),
                    };
                    return Err(Error::new(pos, message));
                }
                Some(_) => {}
                None => found = Some((new, pos)),
            }
        }
        Ok(found)
    }

    /// Builds an object with ordinary fields.
    fn object(
        &mut self,
        id: usize,
        rules: Vec<Active<'a, '_>>,
        rest: Option<Rest>,
        config: &Children<'a>,
        context: Context,
    ) -> Result<Vec<usize>> {
        let depth = self.path.len();
        let mut fields: Vec<(&'a str, Vec<Active>)> = Vec::new();
        let mut index = HashMap::new();
        for active in rules {
            let name = match active.rule.path.get(depth) {
                None => continue,
                Some(Step::Key(key)) => key.name.as_str(),
                Some(Step::List(_) | Step::All | Step::Item) => {
                    let path = self.show();
                    let message =
                        format!("`{path}` has no key set; declare one with `obj {path}.[...]`");
                    return Err(Error::new(active.rule.pos, message));
                }
            };
            let i = *index.entry(name).or_insert_with(|| {
                fields.push((name, Vec::new()));
                fields.len() - 1
            });
            fields[i].1.push(active);
        }

        for (name, child) in config {
            if !index.contains_key(name) {
                if rest.is_some() {
                    continue;
                }
                let path = self.show_child(name);
                self.mistake(child.place, format!("unknown field `{path}`"));
            } else if let Some(place) = child.list {
                let message = format!(
                    "`{}` has no key set, so brackets cannot be used",
                    self.show()
                );
                self.mistake(place, message);
            }
        }
        let mut nodes = Vec::new();
        for (name, rules) in fields {
            let child = self.tree.add(Part::Key(name), Some(id), false);
            self.child(child, rules, config.get(name), context)?;
            nodes.push(child);
        }
        if let Some(rest) = rest {
            let others = config.iter().filter(|(name, _)| !index.contains_key(*name));
            nodes.extend(self.undeclared(id, rest, others)?);
        }
        Ok(nodes)
    }

    /// Builds fields that only the config mentions.
    fn undeclared<'c>(
        &mut self,
        parent: usize,
        rest: Rest,
        fields: impl Iterator<Item = (&'c &'a str, &'c ConfigNode<'a>)>,
    ) -> Result<Vec<usize>>
    where
        'a: 'c,
    {
        let mut nodes = Vec::new();
        for (name, config) in fields {
            let part = Part::Key(name);
            let id = self.tree.add(part, Some(parent), true);
            self.path.push(part);
            self.tree.nodes[id].kind = match &config.kind {
                ConfigKind::Value(expr) => {
                    let value = Some((config.place.origin, *expr));
                    self.set(id, rest.ty, false, None, value)?
                }
                ConfigKind::Object(children) if rest.deep => NodeKind::Object {
                    children: self.undeclared(id, rest, children.iter())?,
                    collection: false,
                    rest: None,
                },
                ConfigKind::Object(_) => {
                    let message =
                        format!("`{}` cannot be a block, because of `{rest}`", self.show());
                    self.mistake(config.place, message);
                    NodeKind::Broken
                }
            };
            self.path.pop();
            nodes.push(id);
        }
        Ok(nodes)
    }

    /// A field with its value. An `any` field with a list of blocks becomes a list.
    fn set(
        &mut self,
        id: usize,
        ty: ValueType,
        optional: bool,
        range: Option<(Val, Val)>,
        value: Option<(Origin, &'a Expr)>,
    ) -> Result<NodeKind<'a>> {
        if let Some((origin, expr)) = value
            && ty.is_any()
            && let ExprKind::Objects(_) = expr.kind
        {
            let items = self.items(id, expr, origin, None)?;
            return Ok(match items {
                None => NodeKind::Broken,
                items => NodeKind::List {
                    optional,
                    items,
                    origin,
                    default: None,
                    any: None,
                },
            });
        }
        Ok(NodeKind::Value {
            ty,
            optional,
            range,
            value,
        })
    }

    /// Builds an object whose keys come from a key set.
    fn collection(
        &mut self,
        id: usize,
        rules: &[Active<'a, '_>],
        key_set: &'a KeyList,
        config: &Children<'a>,
        context: Context,
    ) -> Result<Vec<usize>> {
        let depth = self.path.len();
        let mut keys: Vec<&'a str> = key_set.keys.iter().map(|key| key.name.as_str()).collect();
        let listed: HashSet<&str> = keys.iter().copied().collect();

        if self.applying {
            for (name, child) in config {
                if listed.contains(name) {
                    continue;
                }
                if key_set.star {
                    keys.push(name);
                } else {
                    let message = self.unknown_key(name, key_set);
                    self.mistake(child.place, message);
                }
            }
        } else {
            self.check_key_sets(rules, key_set, &listed)?;
            let mut seen = listed.clone();
            for active in rules {
                let named = match active.rule.path.get(depth) {
                    Some(Step::Key(key)) => std::slice::from_ref(*key),
                    Some(Step::List(list)) => list.keys.as_slice(),
                    Some(Step::All | Step::Item) | None => &[],
                };
                for key in named {
                    if seen.insert(&key.name) {
                        if !key_set.star {
                            return Err(Error::new(key.pos, self.unknown_key(&key.name, key_set)));
                        }
                        keys.push(&key.name);
                    }
                }
            }
            if key_set.star {
                keys.push("");
            }
        }

        let mut nodes = Vec::new();
        for name in keys {
            let matching = rules.iter().filter_map(|active| {
                let rank = match active.rule.path.get(depth)? {
                    Step::Key(key) => (key.name == name).then_some(2),
                    Step::List(list) => list.keys.iter().any(|key| key.name == name).then_some(1),
                    Step::All => Some(0),
                    Step::Item => None,
                }?;
                let mut active = active.clone();
                active.rank.push(rank);
                Some(active)
            });
            let matching = matching.collect();
            let set = config.get(name);
            let mut context = context;
            if let Some(set) = set
                && !listed.contains(name)
            {
                context.new_key = Some((depth + 1, set.place));
            }
            let child = self
                .tree
                .add(Part::Key(name), Some(id), !listed.contains(name));
            self.child(child, matching, set, context)?;
            let key = key_set.keys.iter().find(|key| key.name == name);
            let node = &mut self.tree.nodes[child];
            node.pos = key.map_or(key_set.pos, |key| key.pos);
            node.explicit = true;
            nodes.push(child);
        }
        Ok(nodes)
    }

    /// Checks that repeated key set declarations agree.
    fn check_key_sets(
        &self,
        rules: &[Active],
        first: &KeyList,
        listed: &HashSet<&str>,
    ) -> Result<()> {
        for active in rules {
            let RuleKind::KeySet(list) = active.rule.kind else {
                continue;
            };
            if active.rule.path.len() != self.path.len() {
                continue;
            }
            let names: HashSet<&str> = list.keys.iter().map(|key| key.name.as_str()).collect();
            if list.star != first.star || names != *listed {
                let path = self.show();
                let message = format!("`{path}` already has a different key set at {}", first.pos);
                return Err(Error::new(list.pos, message));
            }
        }
        Ok(())
    }

    /// Fills in a node that has just been added.
    fn child(
        &mut self,
        id: usize,
        rules: Vec<Active<'a, '_>>,
        config: Option<&ConfigNode<'a>>,
        context: Context,
    ) -> Result<()> {
        self.path.push(self.tree.nodes[id].part);
        let depth = self.path.len();
        let own = |active: &&Active| active.rule.declares() && active.rule.path.len() == depth;
        let own_rule = rules.iter().find(own);
        let node = &mut self.tree.nodes[id];
        node.explicit = own_rule.is_some();
        if let Some(active) = own_rule.or(rules.iter().find(|active| active.rule.declares())) {
            node.pos = match active.rule.path.get(depth - 1) {
                Some(Step::Key(key)) => key.pos,
                _ => active.rule.pos,
            };
        }
        self.tree.nodes[id].kind = self.node(id, rules, config, context)?;
        self.path.pop();
        Ok(())
    }

    /// Builds a list of objects. `first` is a rule that declares it.
    fn objects(
        &mut self,
        id: usize,
        rules: &[Active<'a, '_>],
        first: &Rule<'a>,
        config: Option<&ConfigNode<'a>>,
        context: Context,
    ) -> Result<NodeKind<'a>> {
        let depth = self.path.len();
        let RuleKind::Objects { optional } = first.kind else {
            return Ok(NodeKind::Broken);
        };
        let mut defaults = Vec::new();
        let mut item_rules = Vec::new();
        for active in rules {
            let rule = active.rule;
            let other = match (rule.path.get(depth), &rule.kind) {
                (Some(Step::Item), _) => {
                    item_rules.push(active.clone());
                    continue;
                }
                (Some(_), _) | (None, RuleKind::Object { declares: false }) => {
                    let message = format!(
                        "`{}` is a list of objects, so a path cannot point into it",
                        self.show()
                    );
                    return Err(Error::new(rule.pos, message));
                }
                (None, RuleKind::Objects { optional: new }) if *new == optional => continue,
                (None, RuleKind::Objects { .. }) => {
                    let mark = if optional { "?" } else { "" };
                    let (path, pos) = (self.show(), first.pos);
                    let message = format!("`{path}` is already declared as `obj[]{mark}` at {pos}");
                    return Err(Error::new(rule.pos, message));
                }
                (
                    None,
                    RuleKind::Value {
                        ty: None, default, ..
                    },
                ) => {
                    defaults.extend(default.map(|default| (active, default)));
                    continue;
                }
                (None, RuleKind::Value { .. }) => "a value",
                (None, RuleKind::Object { .. } | RuleKind::KeySet(_) | RuleKind::Rest(_)) => {
                    "an object"
                }
            };
            let path = self.show();
            let message = format!("`{path}` is used as both a list of objects and {other}");
            return Err(Error::new(rule.pos.max(first.pos), message));
        }
        let default = self.most_specific(&defaults)?;

        // Check what any item could contain, even if there are none.
        let any = match self.applying {
            true => None,
            false => Some(self.item(id, None, &item_rules, None, context)?),
        };
        let (origin, value) = match config.map(|config| (&config.kind, config.place)) {
            Some((ConfigKind::Value(expr), place)) => (place.origin, Some(*expr)),
            Some((ConfigKind::Object(_), place)) => {
                let path = self.show();
                let message = format!("`{path}` is a list of objects; write `[{{ ... }}]`");
                self.mistake(place, message);
                return Ok(NodeKind::Broken);
            }
            None => (Origin::Template, default),
        };
        let Some(value) = value else {
            if self.applying && !optional {
                self.missing(context);
                return Ok(NodeKind::Broken);
            }
            return Ok(NodeKind::List {
                optional,
                items: None,
                origin,
                default,
                any,
            });
        };

        let outer = std::mem::replace(&mut self.applying, true);
        let items = self.items(id, value, origin, Some(&item_rules));
        self.applying = outer;
        Ok(match items? {
            None => NodeKind::Broken,
            items => NodeKind::List {
                optional,
                items,
                origin,
                default,
                any,
            },
        })
    }

    /// Builds the items of a list's value. `None` if it is not a list of objects.
    /// Without `rules`, the items accept any field.
    fn items(
        &mut self,
        list: usize,
        value: &'a Expr,
        origin: Origin,
        rules: Option<&[Active<'a, '_>]>,
    ) -> Result<Option<Vec<usize>>> {
        let items = match &value.kind {
            ExprKind::Objects(items) => items.as_slice(),
            ExprKind::List(items) if items.is_empty() => &[],
            _ => {
                let path = self.show();
                let message = format!("`{path}` is a list of objects; write `[{{ ... }}]`");
                self.mistake(origin.at(value.pos), message);
                return Ok(None);
            }
        };
        let mut nodes = Vec::new();
        for (index, item) in items.iter().enumerate() {
            self.path.push(Part::Item(Some(index)));
            let children = self.merging.object(&item.body, origin, &self.path);
            self.path.pop();
            let children = match children {
                Ok(children) => children,
                Err(mistake) => {
                    self.merging.mistakes.push(mistake);
                    return Ok(None);
                }
            };
            let Some(rules) = rules else {
                let part = Part::Item(Some(index));
                let id = self.tree.add(part, Some(list), false);
                self.path.push(part);
                let children = self.undeclared(id, ANYTHING, children.iter())?;
                self.path.pop();
                self.tree.nodes[id].kind = NodeKind::Object {
                    children,
                    collection: false,
                    rest: None,
                };
                nodes.push(id);
                continue;
            };
            let place = origin.at(item.pos);
            let config = ConfigNode {
                place,
                list: None,
                kind: ConfigKind::Object(children),
            };
            let context = Context {
                place,
                new_key: None,
            };
            nodes.push(self.item(list, Some(index), rules, Some(&config), context)?);
        }
        Ok(Some(nodes))
    }

    fn item(
        &mut self,
        list: usize,
        index: Option<usize>,
        rules: &[Active<'a, '_>],
        config: Option<&ConfigNode<'a>>,
        context: Context,
    ) -> Result<usize> {
        let part = Part::Item(index);
        let id = self.tree.add(part, Some(list), false);
        self.path.push(part);
        self.tree.nodes[id].kind = self.node(id, rules.to_vec(), config, context)?;
        self.path.pop();
        Ok(id)
    }

    fn value(
        &mut self,
        id: usize,
        rules: &[Active<'a, '_>],
        config: Option<&ConfigNode<'a>>,
        context: Context,
    ) -> Result<NodeKind<'a>> {
        let mut declared: Option<(ValueType, bool, Pos)> = None;
        let mut range: Option<&Range> = None;
        let mut defaults = Vec::new();
        for active in rules {
            let RuleKind::Value {
                ty: rule_ty,
                optional,
                default,
                range: rule_range,
            } = active.rule.kind
            else {
                continue;
            };
            if let Some(new) = rule_ty {
                match declared {
                    Some((old, old_optional, pos)) if (old, old_optional) != (new, optional) => {
                        let path = self.show();
                        let mark = if old_optional { "?" } else { "" };
                        let message =
                            format!("`{path}` is already declared as `{old}{mark}` at {pos}");
                        return Err(Error::new(active.rule.pos, message));
                    }
                    Some(_) => {}
                    None => declared = Some((new, optional, active.rule.pos)),
                }
            }
            if let Some(new) = rule_range {
                if let Some(old) = range {
                    let message = format!("`{}` already has a range at {}", self.show(), old.pos);
                    return Err(Error::new(new.pos, message));
                }
                range = Some(new);
            }
            if let Some(default) = default {
                defaults.push((active, default));
            }
        }
        let Some((ty, optional, _)) = declared else {
            // `node` has already checked that some rule declares this field.
            let pos = rules.first().map_or(Pos::START, |active| active.rule.pos);
            return Err(Error::new(
                pos,
                format!("`{}` is not declared", self.show()),
            ));
        };
        let range = range.map(|range| self.range(range, ty)).transpose()?;
        let default = self.most_specific(&defaults)?;
        if let Some((active, _)) = defaults.first()
            && ty.is_any()
        {
            let message = format!("`{}` can have any type, but no default", self.show());
            return Err(Error::new(active.rule.pos, message));
        }

        let value = match config.map(|config| (&config.kind, config.place)) {
            Some((ConfigKind::Value(expr), place)) => Some((place.origin, *expr)),
            Some((ConfigKind::Object(_), place)) => {
                let message = match ty.is_any() {
                    true => format!("`{}` can have any value, but not a block", self.show()),
                    false => format!("`{}` is a `{ty}`, not an object", self.show()),
                };
                self.mistake(place, message);
                return Ok(NodeKind::Broken);
            }
            None if self.applying && default.is_none() && !optional => {
                self.missing(context);
                return Ok(NodeKind::Broken);
            }
            None => default.map(|expr| (Origin::Template, expr)),
        };
        self.set(id, ty, optional, range, value)
    }

    fn range(&self, range: &Range, ty: ValueType) -> Result<(Val, Val)> {
        if ty.list || matches!(ty.scalar, Scalar::Bool | Scalar::String | Scalar::Any) {
            let message = format!("`{}` is a `{ty}`, which cannot have a range", self.show());
            return Err(Error::new(range.pos, message));
        }
        let bound = |number| {
            convert_number(number, ty.scalar)
                .map_err(|message| Error::new(range.pos, format!("invalid range: {message}")))
        };
        let (min, max) = (bound(range.min)?, bound(range.max)?);
        if min.compare(&max) == Some(Ordering::Greater) {
            let message = "range is empty: its minimum is above its maximum";
            return Err(Error::new(range.pos, message));
        }
        Ok((min, max))
    }

    fn most_specific(&self, defaults: &[(&Active, &'a Expr)]) -> Result<Option<&'a Expr>> {
        let best = defaults
            .iter()
            .reduce(|a, b| if a.0.beats(b.0) { a } else { b });
        let Some(best) = best else {
            return Ok(None);
        };
        let rival = defaults
            .iter()
            .find(|other| !std::ptr::eq(*other, best) && !best.0.beats(other.0));
        if let Some(rival) = rival {
            let (a, b) = (best.0.rule.pos, rival.0.rule.pos);
            let message = format!(
                "`{}` already has a default at {}, and neither is more specific",
                self.show(),
                a.min(b)
            );
            return Err(Error::new(a.max(b), message));
        }
        Ok(Some(best.1))
    }

    // Messages

    fn show(&self) -> String {
        show_path(&self.path)
    }

    fn show_child(&self, name: &'a str) -> String {
        let mut path = self.path.clone();
        path.push(Part::Key(name));
        show_path(&path)
    }

    fn unknown_key(&self, name: &str, key_set: &KeyList) -> String {
        let keys: Vec<String> = key_set.keys.iter().map(|key| show_key(&key.name)).collect();
        let (path, keys) = (self.show(), keys.join(", "));
        format!("`{path}` has no key {name:?}; its keys are {keys}")
    }

    /// Records a mistake in the values being applied.
    fn mistake(&mut self, place: Place, message: String) {
        self.merging.mistakes.push(place.mistake(message));
    }

    fn missing(&mut self, context: Context) {
        let Some((depth, place)) = context.new_key else {
            let message = format!("missing required field `{}`", self.show());
            return self.mistake(context.place, message);
        };
        // The key may be a misspelling of an existing one, so say it is new.
        let collection = show_path(&self.path[..depth - 1]);
        let Part::Key(key) = self.path[depth - 1] else {
            return;
        };
        let field = &self.path[depth..];
        let message = if field.is_empty() {
            format!("new key {key:?} in `{collection}` has no value")
        } else {
            let field = show_path(field);
            format!("new key {key:?} in `{collection}` is missing required field `{field}`")
        };
        self.mistake(place, message);
    }
}
