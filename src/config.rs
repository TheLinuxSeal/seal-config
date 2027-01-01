//! Merges the statements of a config and its imports into a tree, expanding key lists.
//! Nothing here looks at the template.

use crate::ast::*;
use crate::error::{Mistake, Origin, Place};
use crate::files::{ConfigFile, MAX_IMPORT_DEPTH, too_deep};
use crate::parser::{Part, show_path};
use crate::rules::{Definitions, check_depth};
use crate::tree::{ROOT, Tree};
use crate::{Diagnostic, Error, MAX_FIELDS, Note, Pos, Source};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};

/// An `Err` means that the config is too large or too deep to continue.
type Result<T> = std::result::Result<T, Mistake>;

pub type Children<'a> = BTreeMap<&'a str, ConfigNode<'a>>;

#[derive(Debug)]
pub struct ConfigNode<'a> {
    /// Where the config first mentions this key.
    pub place: Place,
    /// Set if the key was ever selected with brackets.
    pub list: Option<Place>,
    pub kind: ConfigKind<'a>,
}

#[derive(Debug)]
pub enum ConfigKind<'a> {
    Value(&'a Expr),
    Object(Children<'a>),
}

/// A file in one of the places that import it. It is evaluated separately in each.
#[derive(Debug)]
pub struct Unit {
    /// An index into the files of the config.
    pub file: usize,
    /// The unit that imports this one, and where.
    pub importer: Option<(usize, Pos)>,
    /// The object that the file adds to, as an index into `Homes`.
    pub home: usize,
    depth: usize,
}

/// The objects that files are imported into. They share the steps of their paths,
/// because there can be very many.
#[derive(Debug)]
pub struct Homes<'a> {
    /// Each step with the one before it, which comes earlier. The first is the root.
    steps: Vec<(usize, Part<'a>)>,
    index: HashMap<(usize, Part<'a>), usize>,
}

impl<'a> Homes<'a> {
    fn add(&mut self, path: &[Part<'a>]) -> usize {
        path.iter().fold(0, |before, &part| {
            *self.index.entry((before, part)).or_insert_with(|| {
                self.steps.push((before, part));
                self.steps.len() - 1
            })
        })
    }

    /// Finds the node of each object in the tree. `None` if there is no such object.
    fn nodes(&self, tree: &Tree<'a>) -> Vec<Option<usize>> {
        let mut nodes = vec![Some(ROOT)];
        for &(before, part) in &self.steps[1..] {
            nodes.push(nodes[before].and_then(|node| tree.step(node, part)));
        }
        nodes
    }
}

/// What is known about a config while it is being merged. Lists of objects are merged
/// later than the rest, when the tree is built.
pub struct Merging<'a> {
    files: &'a [ConfigFile],
    /// The first is the config itself.
    pub units: Vec<Unit>,
    /// The objects that each file has been added to, since a second time has no effect.
    imported: HashSet<(usize, usize)>,
    pub homes: Homes<'a>,
    /// How many fields and imports there are so far.
    count: usize,
    pub mistakes: Vec<Mistake>,
}

impl<'a> Merging<'a> {
    pub fn new(files: &'a [ConfigFile]) -> Self {
        let config = Unit {
            file: 0,
            importer: None,
            home: 0,
            depth: 0,
        };
        Merging {
            files,
            units: vec![config],
            imported: HashSet::new(),
            homes: Homes {
                steps: vec![(0, Part::Key(""))],
                index: HashMap::new(),
            },
            count: 0,
            mistakes: Vec::new(),
        }
    }

    /// Merges the whole config.
    pub fn config(&mut self) -> Result<Children<'a>> {
        let files = self.files;
        match files.first() {
            Some(config) => self.object(&config.stmts, Origin::Config(0), &[]),
            None => Ok(Children::new()),
        }
    }

    /// Merges the contents of the object at `path`. Mistakes are added to `mistakes`.
    pub fn object(
        &mut self,
        stmts: &'a [ConfigStmt],
        origin: Origin,
        path: &[Part<'a>],
    ) -> Result<Children<'a>> {
        let mut root = Children::new();
        let mut merger = Merger {
            path: path.to_vec(),
            origin,
            merging: self,
        };
        merger.stmts(&mut root, stmts)?;
        Ok(root)
    }

    fn add(&mut self, place: Place) -> Result<()> {
        self.count += 1;
        if self.count > MAX_FIELDS {
            return Err(place.mistake(format!("config sets more than {MAX_FIELDS} fields")));
        }
        Ok(())
    }

    /// Turns a mistake into what the user sees.
    pub fn diagnostic(&self, mistake: Mistake) -> Diagnostic {
        let file = |origin| match origin {
            Origin::Template => None,
            Origin::Config(unit) => Some(self.units[unit].file),
        };
        let source = file(mistake.origin).map_or(Source::Template, Source::Config);
        let mut diagnostic = source.error(mistake.error);
        for (origin, error) in mistake.notes {
            if let Some(file) = file(origin) {
                diagnostic.notes.push(Note { file, error });
            }
            // The mistake itself is in the template, so this is the only hint at how the
            // config gets there.
            if mistake.origin == Origin::Template {
                self.add_importers(origin, &mut diagnostic.notes);
            }
        }
        self.add_importers(mistake.origin, &mut diagnostic.notes);
        diagnostic
    }

    fn add_importers(&self, mut origin: Origin, notes: &mut Vec<Note>) {
        while let Origin::Config(unit) = origin
            && let Some((importer, pos)) = self.units[unit].importer
        {
            let note = Note::imported(self.units[importer].file, pos);
            if !notes.contains(&note) {
                notes.push(note);
            }
            origin = Origin::Config(importer);
        }
    }
}

/// The locals and functions of each file, and the files in every place that imports
/// them.
pub struct Scopes<'a, 'm> {
    pub files: &'m [Definitions<'a>],
    pub units: &'m [Unit],
    pub homes: &'m Homes<'a>,
}

impl<'a, 'm> Scopes<'a, 'm> {
    /// The definitions of each unit, and the node of the object that it adds to.
    pub fn resolve(&self, tree: &Tree<'a>) -> Vec<(&'m Definitions<'a>, Option<usize>)> {
        let nodes = self.homes.nodes(tree);
        let units = self.units.iter();
        units
            .map(|unit| (&self.files[unit.file], nodes[unit.home]))
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Content<'a> {
    Value(&'a Expr),
    Body(&'a [ConfigStmt]),
}

struct Merger<'a, 'm> {
    path: Vec<Part<'a>>,
    origin: Origin,
    merging: &'m mut Merging<'a>,
}

impl<'a> Merger<'a, '_> {
    fn stmts(&mut self, into: &mut Children<'a>, stmts: &'a [ConfigStmt]) -> Result<()> {
        for stmt in stmts {
            let (path, content) = match stmt {
                ConfigStmt::Local(_) | ConfigStmt::Function(_) => continue,
                ConfigStmt::Assign { path, value } => (path, Content::Value(value)),
                ConfigStmt::Block { path, body } => (path, Content::Body(body)),
                ConfigStmt::Import(import) => {
                    self.import(into, import)?;
                    continue;
                }
            };
            check_depth(self.path.len() + path.segments.len(), path.pos)
                .map_err(|e| self.origin.at(e.pos).mistake(e.message))?;
            self.insert(into, &path.segments, content)?;
        }
        Ok(())
    }

    /// Adds the contents of another file.
    fn import(&mut self, into: &mut Children<'a>, import: &'a Import) -> Result<()> {
        let Origin::Config(importer) = self.origin else {
            return Ok(());
        };
        let files = self.merging.files;
        let unit = &self.merging.units[importer];
        let depth = unit.depth + 1;
        // If this file cannot be read, that has been reported already.
        let Some(&file) = files[unit.file].imports.get(&import.path) else {
            return Ok(());
        };
        let place = self.origin.at(import.pos);
        self.merging.add(place)?;
        if depth > MAX_IMPORT_DEPTH {
            return Err(place.mistake(too_deep()));
        }
        let home = self.merging.homes.add(&self.path);
        if !self.merging.imported.insert((file, home)) {
            return Ok(());
        }
        let outer = self.origin;
        self.origin = Origin::Config(self.merging.units.len());
        self.merging.units.push(Unit {
            file,
            importer: Some((importer, import.pos)),
            home,
            depth,
        });
        self.stmts(into, &files[file].stmts)?;
        self.origin = outer;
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
        let (keys, list) = match segment {
            Segment::Key(key) => (std::slice::from_ref(key), None),
            Segment::List(list) => (list.keys.as_slice(), Some(self.origin.at(list.pos))),
        };
        for key in keys {
            self.merging.add(self.origin.at(key.pos))?;
            self.path.push(Part::Key(&key.name));
            self.insert_key(into, key, list, rest, content)?;
            self.path.pop();
        }
        Ok(())
    }

    fn insert_key(
        &mut self,
        into: &mut Children<'a>,
        key: &'a Key,
        list: Option<Place>,
        rest: &'a [Segment],
        content: Content<'a>,
    ) -> Result<()> {
        let place = self.origin.at(key.pos);
        let value = match content {
            Content::Value(value) if rest.is_empty() => Some(value),
            _ => None,
        };
        let node = match into.entry(&key.name) {
            Entry::Vacant(entry) => entry.insert(ConfigNode {
                place,
                list,
                kind: match value {
                    Some(value) => ConfigKind::Value(value),
                    None => ConfigKind::Object(Children::new()),
                },
            }),
            Entry::Occupied(entry) => {
                let node = entry.into_mut();
                node.list = node.list.or(list);
                let twice = match (&node.kind, value) {
                    (ConfigKind::Object(_), None) => None,
                    (ConfigKind::Value(_), Some(_)) => Some(true),
                    _ => Some(false),
                };
                if let Some(twice) = twice {
                    self.conflict(place, node.place, twice);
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

    /// Reports that the current path is set again at `place`: `twice`, or as both a
    /// value and an object.
    fn conflict(&mut self, place: Place, first: Place, twice: bool) {
        let path = show_path(&self.path);
        let mistake = if place.origin == first.origin {
            let problem = match twice {
                true => "is already set at",
                false => "is used as both a value and an object; see",
            };
            place.mistake(format!("`{path}` {problem} {}", first.pos))
        } else {
            // The position alone would not say which file it is in.
            let (problem, note) = match twice {
                true => ("is already set in another file", "set here"),
                false => ("is used as both a value and an object", "first used here"),
            };
            let mut mistake = place.mistake(format!("`{path}` {problem}"));
            let note = Error::new(first.pos, note);
            mistake.notes.push((first.origin, note));
            mistake
        };
        self.merging.mistakes.push(mistake);
    }
}
