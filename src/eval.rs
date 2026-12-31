//! Evaluates the expressions of a template and a config.
//!
//! When a template is checked alone, every reference to a field gives an
//! unknown value of the field's type, since a config may override it. Types are
//! then fully checked, but only errors that no config can avoid are reported.

use crate::ast::*;
use crate::rules::Definitions;
use crate::tree::{NodeKind, ROOT, Tree};
use crate::types::{Val, convert_number};
use crate::{Diagnostic, Error, Pos, Source};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

/// How deeply expressions, references and calls may lead into each other. Must
/// be low enough for a debug build to stay within a 2 MB thread stack.
const MAX_EVAL_DEPTH: usize = 128;

/// Roughly how many bytes all evaluation together may produce. Short chains of
/// functions or strings can otherwise double their work at every step.
const MAX_WORK: usize = 1 << 28;

/// Why evaluation stopped.
enum Stop {
    Error(Diagnostic),
    /// The cause has already been reported elsewhere.
    Reported,
}

type Eval<T> = Result<T, Stop>;

#[derive(Clone)]
enum State {
    Active,
    Done(Val),
    Failed,
}

/// Something evaluated once, whose value other expressions can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Item<'a> {
    Field(usize),
    Local(Source, &'a str),
    /// The check of a function's body.
    Function(Source, &'a str),
}

/// Where an expression is, which decides what its names mean.
#[derive(Clone, Copy)]
struct Scope<'a, 's> {
    source: Source,
    /// The field being set, or `None` in a local or function.
    field: Option<usize>,
    /// The parameters of the enclosing function and its variables so far.
    names: &'s [(&'a str, Val)],
    /// The function's variables that do not have a value yet.
    pending: &'a [Local],
}

impl<'a> Scope<'a, '_> {
    fn outside_function(source: Source, field: Option<usize>) -> Self {
        Scope {
            source,
            field,
            names: &[],
            pending: &[],
        }
    }
}

/// What an expression's value is for. Used in messages.
#[derive(Clone, Copy)]
enum Target<'a> {
    Field(usize),
    Local(&'a str),
    Argument(&'a str, &'a str),
    Result(&'a str),
}

/// Evaluates every field, along with the locals and functions of the file being
/// checked. Returns a value for each node of the tree that has one.
pub fn evaluate<'a>(
    tree: &Tree<'a>,
    template: &Definitions<'a>,
    config: Option<&Definitions<'a>>,
) -> Result<Vec<Option<Val>>, Vec<Diagnostic>> {
    let none = Definitions::default();
    let mut evaluator = Evaluator {
        tree,
        template,
        config: config.unwrap_or(&none),
        checking: config.is_none(),
        fields: vec![None; tree.nodes.len()],
        locals: HashMap::new(),
        functions: HashMap::new(),
        reads: HashMap::new(),
        reading: BTreeSet::new(),
        depth: 0,
        work: 0,
        errors: Vec::new(),
    };
    evaluator.run();
    if !evaluator.errors.is_empty() {
        return Err(evaluator.errors);
    }
    let value = |state| match state {
        Some(State::Done(value)) => Some(value),
        _ => None,
    };
    Ok(evaluator.fields.into_iter().map(value).collect())
}

/// The number that an expression consists of, if it is only a number.
fn literal(expr: &Expr) -> Option<Number> {
    match &expr.kind {
        ExprKind::Number(number) => Some(*number),
        ExprKind::Neg(inner) => match inner.kind {
            ExprKind::Number(Number::Float { value, single }) => Some(Number::Float {
                value: -value,
                single: -single,
            }),
            _ => None,
        },
        _ => None,
    }
}

struct Evaluator<'a, 't> {
    tree: &'t Tree<'a>,
    template: &'t Definitions<'a>,
    config: &'t Definitions<'a>,
    /// Whether the template is being checked alone.
    checking: bool,
    fields: Vec<Option<State>>,
    locals: HashMap<(Source, &'a str), State>,
    /// Functions whose bodies have been checked, or are being checked now.
    functions: HashMap<(Source, &'a str), State>,
    /// What each finished item read, to explain errors.
    reads: HashMap<Item<'a>, BTreeSet<Item<'a>>>,
    /// What the item being evaluated has read so far.
    reading: BTreeSet<Item<'a>>,
    depth: usize,
    work: usize,
    errors: Vec<Diagnostic>,
}

fn stop<T>(source: Source, pos: Pos, message: impl Into<String>) -> Eval<T> {
    Err(Stop::Error(source.error(Error::new(pos, message))))
}

impl<'a, 't> Evaluator<'a, 't> {
    fn run(&mut self) {
        let (source, defs) = if self.checking {
            (Source::Template, self.template)
        } else {
            (Source::Config, self.config)
        };
        // Errors are recorded as they are found, so the results are not needed.
        for function in defs.functions.values() {
            let _ = self.check_function(source, function);
        }
        for local in defs.locals.values() {
            let _ = self.local(source, local);
        }
        for id in 0..self.tree.nodes.len() {
            if self.fields[id].is_none() {
                self.field(id);
            }
        }
    }

    /// Counts the size of a new value against the limit.
    fn spend(&mut self, size: usize, source: Source, pos: Pos) -> Eval<()> {
        if self.work > MAX_WORK {
            return Err(Stop::Reported);
        }
        self.work = self.work.saturating_add(size);
        if self.work > MAX_WORK {
            return stop(source, pos, "expressions need too much memory or time");
        }
        Ok(())
    }

    // Definitions. Each is evaluated at most once.

    fn field(&mut self, id: usize) {
        let NodeKind::Value {
            ty, range, value, ..
        } = &self.tree.nodes[id].kind
        else {
            return;
        };
        let Some((source, expr)) = value else {
            return;
        };
        self.fields[id] = Some(State::Active);
        let scope = Scope::outside_function(*source, Some(id));
        let state = self.run_item(Item::Field(id), |this| {
            this.typed(expr, *ty, Target::Field(id), scope)
                .and_then(|value| {
                    if let Some((min, max)) = range
                        && (value.compare(min) == Some(Ordering::Less)
                            || value.compare(max) == Some(Ordering::Greater))
                    {
                        let show =
                            |value: &Val| value.data(*ty).map_or(String::new(), |d| d.to_string());
                        let (path, value) = (this.tree.show(id), show(&value));
                        let (min, max) = (show(min), show(max));
                        let message =
                            format!("`{path}`: {value} is outside the range {min}..{max}");
                        return stop(*source, expr.pos, message);
                    }
                    Ok(value)
                })
        });
        self.fields[id] = Some(state);
    }

    /// Evaluates an item, keeping track of what it reads. An error is recorded
    /// here once, so that whatever depends on the item can stay silent.
    fn run_item(&mut self, item: Item<'a>, evaluate: impl FnOnce(&mut Self) -> Eval<Val>) -> State {
        let outer = std::mem::take(&mut self.reading);
        let result = evaluate(self);
        let reads = std::mem::replace(&mut self.reading, outer);
        self.reads.insert(item, reads);
        match result {
            Ok(value) => State::Done(value),
            Err(Stop::Reported) => State::Failed,
            Err(Stop::Error(mut error)) => {
                // The template is valid by itself, so the config's values broke it.
                if error.source == Source::Template && !self.checking {
                    error.notes = self.causes(item);
                }
                self.errors.push(error);
                State::Failed
            }
        }
    }

    /// Finds the values set by the config that an item depends on. Does not look
    /// past them to the values that they were calculated from.
    fn causes(&self, item: Item<'a>) -> Vec<Error> {
        let mut notes = Vec::new();
        let mut seen = BTreeSet::from([item]);
        let mut queue = vec![item];
        while let Some(item) = queue.pop() {
            for &read in self.reads.get(&item).into_iter().flatten() {
                if !seen.insert(read) {
                    continue;
                }
                if let Item::Field(id) = read
                    && let NodeKind::Value { ty, value, .. } = &self.tree.nodes[id].kind
                    && let Some((Source::Config, expr)) = value
                {
                    let path = self.tree.show(id);
                    let message = match &self.fields[id] {
                        Some(State::Done(value)) => match value.data(*ty) {
                            Some(data) => format!("`{path}` is set to {data} here"),
                            None => format!("`{path}` is set here"),
                        },
                        _ => format!("`{path}` is set here"),
                    };
                    notes.push(Error::new(expr.pos, message));
                } else {
                    queue.push(read);
                }
            }
        }
        notes.sort_by_key(|note| note.pos);
        notes
    }

    fn local(&mut self, source: Source, local: &'a Local) -> State {
        let name = local.name.name.as_str();
        if let Some(state) = self.locals.get(&(source, name)) {
            return state.clone();
        }
        self.locals.insert((source, name), State::Active);
        let scope = Scope::outside_function(source, None);
        let state = self.run_item(Item::Local(source, name), |this| {
            this.typed(&local.value, local.ty, Target::Local(name), scope)
        });
        self.locals.insert((source, name), state.clone());
        state
    }

    /// Checks a function's body once, with unknown arguments. Bodies have no
    /// branches, so this also finds every recursive call.
    fn check_function(&mut self, source: Source, function: &'a Function) -> State {
        let name = function.name.name.as_str();
        if let Some(state) = self.functions.get(&(source, name)) {
            return state.clone();
        }
        self.functions.insert((source, name), State::Active);
        let params: Vec<(&str, Val)> = function
            .params
            .iter()
            .map(|param| (param.name.name.as_str(), Val::unknown(param.ty)))
            .collect();
        let state = self.run_item(Item::Function(source, name), |this| {
            this.run_function(source, function, params)
        });
        self.functions.insert((source, name), state.clone());
        state
    }

    /// Evaluates a function's variables in order, then its result.
    fn run_function(
        &mut self,
        source: Source,
        function: &'a Function,
        mut names: Vec<(&'a str, Val)>,
    ) -> Eval<Val> {
        let variables = function.variables.as_slice();
        for (i, variable) in variables.iter().enumerate() {
            let scope = Scope {
                source,
                field: None,
                names: &names,
                pending: &variables[i..],
            };
            let name = variable.name.name.as_str();
            let value = self.typed(&variable.value, variable.ty, Target::Local(name), scope)?;
            names.push((name, value));
        }
        let scope = Scope {
            source,
            field: None,
            names: &names,
            pending: &[],
        };
        let target = Target::Result(&function.name.name);
        self.typed(&function.body, function.ty, target, scope)
    }

    // Expressions

    /// Evaluates an expression and converts it to a type.
    fn typed(
        &mut self,
        expr: &'a Expr,
        ty: ValueType,
        target: Target<'a>,
        scope: Scope<'a, '_>,
    ) -> Eval<Val> {
        if let ExprKind::Objects(_) = expr.kind {
            let message = format!(
                "{}: expected `{ty}`, found a list of objects",
                self.name(target)
            );
            return stop(scope.source, expr.pos, message);
        }
        // Go through list literals here, so that errors point at the element.
        if let (true, ExprKind::List(items)) = (ty.list, &expr.kind) {
            let ty = ValueType { list: false, ..ty };
            let mut values = Vec::new();
            for item in items {
                values.push(self.typed(item, ty, target, scope)?);
            }
            return Ok(Val::List(values));
        }
        let value = self.eval(expr, scope)?;
        let converted = match literal(expr) {
            Some(number) if ty.scalar == Scalar::F32 && !ty.list => {
                convert_number(number, ty.scalar)
            }
            _ => value.convert(ty),
        };
        converted.or_else(|message| {
            let target = self.name(target);
            stop(scope.source, expr.pos, format!("{target}: {message}"))
        })
    }

    fn name(&self, target: Target) -> String {
        match target {
            Target::Field(id) => format!("`{}`", self.tree.show(id)),
            Target::Local(name) => format!("`{name}`"),
            Target::Argument(function, name) => format!("argument `{name}` of `{function}`"),
            Target::Result(function) => format!("result of `{function}`"),
        }
    }

    fn eval(&mut self, expr: &'a Expr, scope: Scope<'a, '_>) -> Eval<Val> {
        if self.depth == MAX_EVAL_DEPTH {
            let message = format!("value depends on more than {MAX_EVAL_DEPTH} nested steps");
            return stop(scope.source, expr.pos, message);
        }
        self.depth += 1;
        let result = self.eval_kind(expr, scope);
        self.depth -= 1;
        let value = result?;
        self.spend(value.size(), scope.source, expr.pos)?;
        Ok(value)
    }

    fn eval_kind(&mut self, expr: &'a Expr, scope: Scope<'a, '_>) -> Eval<Val> {
        match &expr.kind {
            ExprKind::Number(Number::Int(value)) => Ok(Val::Int(*value)),
            ExprKind::Number(Number::Float { value, .. }) => Ok(Val::Float(*value)),
            ExprKind::String(value) => Ok(Val::String(value.clone())),
            ExprKind::Bool(value) => Ok(Val::Bool(*value)),
            ExprKind::CurrentKey => self.current_key(expr.pos, scope),
            ExprKind::Ref(keys) => self.reference(keys, expr.pos, scope),
            ExprKind::Call(name, args) => self.call(name, args, scope),
            ExprKind::List(items) => {
                let mut values = Vec::new();
                for item in items {
                    values.push(self.eval(item, scope)?);
                }
                Ok(Val::List(values))
            }
            // The parser allows these only where `typed` handles them.
            ExprKind::Objects(_) => stop(
                scope.source,
                expr.pos,
                "a list of objects cannot be part of an expression",
            ),
            ExprKind::Neg(inner) => self
                .eval(inner, scope)?
                .negate()
                .or_else(|message| stop(scope.source, expr.pos, message)),
            ExprKind::Chain(first, rest) => {
                let mut left = self.eval(first, scope)?;
                for (op, right) in rest {
                    let right = self.eval(right, scope)?;
                    self.spend(left.size() + right.size(), scope.source, op.pos)?;
                    left = Val::binary(op.kind, left, right)
                        .or_else(|message| stop(scope.source, op.pos, message))?;
                }
                Ok(left)
            }
        }
    }

    fn current_key(&self, pos: Pos, scope: Scope) -> Eval<Val> {
        let Some(field) = scope.field else {
            let message = "`$key` has no meaning in a local or function; pass it as an argument";
            return stop(scope.source, pos, message);
        };
        let mut id = field;
        while let Some(parent) = self.tree.nodes[id].parent {
            if self.tree.is_collection(parent) {
                let name = self.tree.nodes[id].name();
                if name.is_empty() {
                    return Ok(Val::unknown(ValueType {
                        scalar: Scalar::String,
                        list: false,
                    }));
                }
                return Ok(Val::String(name.to_string()));
            }
            id = parent;
        }
        let message = "`$key` can be used only inside a key set such as `[*]`";
        stop(scope.source, pos, message)
    }

    fn definitions(&self, source: Source) -> &'t Definitions<'a> {
        match source {
            Source::Template => self.template,
            Source::Config => self.config,
        }
    }

    /// Looks a name up in the enclosing function, then the file's locals, then the
    /// fields around the one being set.
    fn reference(&mut self, keys: &'a [Key], pos: Pos, scope: Scope<'a, '_>) -> Eval<Val> {
        let name = keys[0].name.as_str();
        let source = scope.source;
        if scope
            .pending
            .iter()
            .any(|variable| variable.name.name == name)
        {
            let message = format!("`{name}` is used before it is defined");
            return stop(source, pos, message);
        }
        let inner = scope.names.iter().find(|(inner, _)| *inner == name);
        let local = self.definitions(source).locals.get(name);
        if (inner.is_some() || local.is_some())
            && let Some(field) = keys.get(1)
        {
            return stop(
                source,
                field.pos,
                format!("`{name}` is a value, not an object"),
            );
        }
        if let Some((_, value)) = inner {
            return Ok(value.clone());
        }
        if let Some(local) = local {
            self.reading.insert(Item::Local(source, name));
            return match self.local(source, local) {
                State::Done(value) => Ok(value),
                State::Failed => Err(Stop::Reported),
                State::Active => stop(source, pos, format!("`{name}` depends on itself")),
            };
        }
        let id = self.find_field(keys, pos, scope)?;
        self.field_value(id, pos, source)
    }

    fn find_field(&self, keys: &'a [Key], pos: Pos, scope: Scope) -> Eval<usize> {
        let tree = self.tree;
        let name = keys[0].name.as_str();
        let source = scope.source;
        let mut object = match scope.field {
            Some(field) => tree.nodes[field].parent,
            None => Some(ROOT),
        };
        let mut found = None;
        while let Some(id) = object {
            // Keys can be chosen by the user, so they must not capture names.
            if !tree.is_collection(id) {
                found = tree.child(id, name);
                if found.is_some() {
                    break;
                }
            }
            object = tree.nodes[id].parent;
        }
        let Some(mut id) = found else {
            let hidden = source == Source::Config && self.template.locals.contains_key(name);
            let message = if hidden {
                format!("`{name}` is local to the template")
            } else if keys.len() == 1 {
                format!("unknown name `{name}`; strings need quotes")
            } else {
                format!("unknown name `{name}`")
            };
            return stop(source, pos, message);
        };
        for key in &keys[1..] {
            let path = || tree.show(id);
            match &tree.nodes[id].kind {
                NodeKind::Broken => return Err(Stop::Reported),
                NodeKind::Value { .. } => {
                    let message = format!("`{}` is a value, not an object", path());
                    return stop(source, key.pos, message);
                }
                NodeKind::List { .. } => return self.list_in_expression(id, key.pos, source),
                NodeKind::Object { .. } => {}
            }
            let Some(child) = tree.child(id, &key.name) else {
                let message = format!("`{}` has no field `{}`", path(), key.name);
                return stop(source, key.pos, message);
            };
            if tree.nodes[child].optional && source == Source::Template {
                let message = format!(
                    "`{}` exists only if a config adds it, so a template cannot refer to it",
                    tree.show(child)
                );
                return stop(source, key.pos, message);
            }
            id = child;
        }
        Ok(id)
    }

    fn list_in_expression<T>(&self, id: usize, pos: Pos, source: Source) -> Eval<T> {
        let message = format!(
            "`{}` is a list of objects, so an expression cannot use it",
            self.tree.show(id)
        );
        stop(source, pos, message)
    }

    fn field_value(&mut self, id: usize, pos: Pos, source: Source) -> Eval<Val> {
        let ty = match &self.tree.nodes[id].kind {
            NodeKind::Broken => return Err(Stop::Reported),
            NodeKind::List { .. } => return self.list_in_expression(id, pos, source),
            NodeKind::Object { .. } => {
                let message = format!("`{}` is an object, not a value", self.tree.show(id));
                return stop(source, pos, message);
            }
            NodeKind::Value { ty, .. } => *ty,
        };
        if self.tree.is_unset(id) {
            let path = self.tree.show(id);
            let message = match source {
                // The template must be valid for every config.
                Source::Template => {
                    format!("`{path}` is optional, so a template cannot refer to it")
                }
                Source::Config => format!("`{path}` is optional, and it is not set"),
            };
            return stop(source, pos, message);
        }
        self.reading.insert(Item::Field(id));
        if matches!(self.fields[id], Some(State::Active)) {
            return stop(
                source,
                pos,
                format!("`{}` depends on itself", self.tree.show(id)),
            );
        }
        if self.checking {
            return Ok(Val::unknown(ty));
        }
        if self.fields[id].is_none() {
            self.field(id);
        }
        match &self.fields[id] {
            Some(State::Done(value)) => Ok(value.clone()),
            _ => Err(Stop::Reported),
        }
    }

    /// Finds a function by name: the file's own, then the template's shared ones.
    fn find_function(&self, name: &Key, source: Source) -> Eval<(Source, &'a Function)> {
        if let Some(function) = self.definitions(source).functions.get(name.name.as_str()) {
            return Ok((source, function));
        }
        let message = match self.template.functions.get(name.name.as_str()) {
            Some(function) if !function.local => return Ok((Source::Template, function)),
            Some(_) => format!("function `{}` is local to the template", name.name),
            None => format!("unknown function `{}`", name.name),
        };
        stop(source, name.pos, message)
    }

    fn call(&mut self, name: &'a Key, args: &'a [Expr], scope: Scope<'a, '_>) -> Eval<Val> {
        let (source, function) = self.find_function(name, scope.source)?;
        let (expected, found) = (function.params.len(), args.len());
        if expected != found {
            let plural = if expected == 1 { "" } else { "s" };
            let message = format!(
                "`{}` takes {expected} argument{plural}, found {found}",
                name.name
            );
            return stop(scope.source, name.pos, message);
        }
        match self.check_function(source, function) {
            State::Done(_) => {}
            State::Failed => return Err(Stop::Reported),
            State::Active => {
                let message = format!("`{}` calls itself; recursion is not allowed", name.name);
                return stop(scope.source, name.pos, message);
            }
        }
        let mut params = Vec::new();
        for (param, arg) in function.params.iter().zip(args) {
            let target = Target::Argument(&name.name, &param.name.name);
            let value = self.typed(arg, param.ty, target, scope)?;
            params.push((param.name.name.as_str(), value));
        }
        let result = self.run_function(source, function, params);
        // The body itself is fine, so blame the call that gave it these values.
        result.map_err(|stop| match stop {
            Stop::Error(inner) => {
                let message = format!("in `{}`: {}", name.name, inner.error.message);
                Stop::Error(scope.source.error(Error::new(name.pos, message)))
            }
            Stop::Reported => Stop::Reported,
        })
    }
}
