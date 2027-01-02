//! Syntax trees. These mirror the source; nothing is merged or evaluated yet.

use crate::Pos;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scalar {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bool,
    String,
    /// Any of the others, or a list. Only for fields, and never together with `list`.
    Any,
}

impl Scalar {
    /// Leaves out `any`, which is not a reserved word.
    pub fn from_name(name: &str) -> Option<Scalar> {
        Some(match name {
            "u8" => Scalar::U8,
            "u16" => Scalar::U16,
            "u32" => Scalar::U32,
            "u64" => Scalar::U64,
            "i8" => Scalar::I8,
            "i16" => Scalar::I16,
            "i32" => Scalar::I32,
            "i64" => Scalar::I64,
            "f32" => Scalar::F32,
            "f64" => Scalar::F64,
            "bool" => Scalar::Bool,
            "string" => Scalar::String,
            _ => return None,
        })
    }
}

impl Scalar {
    pub fn name(self) -> &'static str {
        match self {
            Scalar::U8 => "u8",
            Scalar::U16 => "u16",
            Scalar::U32 => "u32",
            Scalar::U64 => "u64",
            Scalar::I8 => "i8",
            Scalar::I16 => "i16",
            Scalar::I32 => "i32",
            Scalar::I64 => "i64",
            Scalar::F32 => "f32",
            Scalar::F64 => "f64",
            Scalar::Bool => "bool",
            Scalar::String => "string",
            Scalar::Any => "any",
        }
    }
}

/// A type other than `obj`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValueType {
    pub scalar: Scalar,
    pub list: bool,
}

impl ValueType {
    pub fn is_any(self) -> bool {
        self.scalar == Scalar::Any
    }
}

impl std::fmt::Display for ValueType {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(
            f,
            "{}{}",
            self.scalar.name(),
            if self.list { "[]" } else { "" }
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub name: String,
    pub pos: Pos,
}

/// `[a, b, *]`. In configs `star` is always false.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyList {
    pub keys: Vec<Key>,
    pub star: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Segment {
    Key(Key),
    List(KeyList),
}

/// Never empty, and the first segment is always a `Key`.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub segments: Vec<Segment>,
    pub pos: Pos,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Int(i128),
    Float {
        value: f64,
        /// The same number rounded straight to an `f32`. Rounding `value` again
        /// would sometimes give a neighbouring number.
        single: f32,
    },
}

/// What an object accepts besides the fields that the template declares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rest {
    pub ty: ValueType,
    /// Whether they can also be blocks of such fields, to any depth.
    pub deep: bool,
}

impl Rest {
    /// What stands for the names in a template.
    pub fn brackets(&self) -> &'static str {
        if self.deep { "[**]" } else { "[*]" }
    }
}

/// As in a template.
impl std::fmt::Display for Rest {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} {}", self.ty, self.brackets())
    }
}

/// What a field accepts besides its type: `in 0..3` or `each in ["a", "b"]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    /// Whether it is about the items of a list.
    pub each: bool,
    pub allowed: Allowed,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Allowed {
    /// The lowest and the highest allowed number.
    Range(Number, Number),
    Values(Vec<(Literal, Pos)>),
}

impl Allowed {
    /// For messages.
    pub fn describe(&self) -> &'static str {
        match self {
            Allowed::Range(..) => "a range",
            Allowed::Values(_) => "a list of allowed values",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Number(Number),
    String(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Number(Number),
    String(String),
    Bool(bool),
    /// `$key`
    CurrentKey,
    Ref(Vec<Key>),
    List(Vec<Expr>),
    /// `[{ a = 1; }]`. Only ever the whole value of an assignment, and never empty.
    Objects(Vec<ObjectItem>),
    Call(Key, Vec<Expr>),
    Neg(Box<Expr>),
    /// Operators of equal precedence, applied left to right. Kept flat so that
    /// a long chain cannot produce a deeply nested tree.
    Chain(Box<Expr>, Vec<(Op, Expr)>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Op {
    pub kind: BinaryOp,
    pub pos: Pos,
}

/// One `{ ... }` or import in a list of objects.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectItem {
    pub body: Vec<ConfigStmt>,
    pub pos: Pos,
}

/// `local string x = "a";`
#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub ty: ValueType,
    pub name: Key,
    pub value: Expr,
}

/// `u8 double(u8 x) { return x * 2; }`
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// Whether it is private to its file. Always true in configs.
    pub local: bool,
    pub ty: ValueType,
    pub name: Key,
    pub params: Vec<Param>,
    /// Evaluated in order, before the body.
    pub variables: Vec<Local>,
    /// The returned expression.
    pub body: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub ty: ValueType,
    pub name: Key,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplateStmt {
    pub kind: TemplateStmtKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TemplateStmtKind {
    Local(Local),
    Function(Function),
    /// `u8 a.b = 1 in 0..3;`
    Field {
        ty: ValueType,
        /// `u8? a.b;`: left out of the result if nothing sets it.
        optional: bool,
        path: Path,
        default: Option<Expr>,
        limit: Option<Limit>,
    },
    /// `obj a.b = { ... }`; the body is empty for `obj a.b;`
    Object {
        path: Path,
        body: Vec<TemplateStmt>,
    },
    /// `obj[] a.b { ... }`
    Objects {
        optional: bool,
        path: Path,
        /// What every item contains.
        body: Vec<TemplateStmt>,
    },
    /// `u8 [*];` or `u8 a.b.[**];`
    Rest {
        /// The object that it is about, or `None` for the one around it.
        path: Option<Path>,
        rest: Rest,
    },
    /// `a.b = 1;`
    Assign {
        path: Path,
        value: Expr,
    },
    /// `a.b = { ... }`
    Block {
        path: Path,
        body: Vec<TemplateStmt>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigStmt {
    Local(Local),
    Function(Function),
    Assign {
        path: Path,
        value: Expr,
    },
    Block {
        path: Path,
        body: Vec<ConfigStmt>,
    },
    /// Adds to the block around it. `a = import("./b.slcf");` is parsed as a block
    /// that contains only this.
    Import(Import),
}

/// `import("./b.slcf")`
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub path: String,
    pub pos: Pos,
}
