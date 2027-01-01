//! Values, and their conversion to a declared type.

use crate::ast::{BinaryOp, Number, Scalar, ValueType};
use crate::parser::quote;
use std::cmp::Ordering;
use std::fmt;

/// A final value that fits its field's type.
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Int(i128),
    F32(f32),
    F64(f64),
    Bool(bool),
    String(String),
    List(Vec<Data>),
}

/// Writes the value in canonical form, as in a compiled file.
impl fmt::Display for Data {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Data::Int(value) => write!(f, "{value}"),
            Data::F32(value) => write!(f, "{value:?}"),
            Data::F64(value) => write!(f, "{value:?}"),
            Data::Bool(value) => write!(f, "{value}"),
            Data::String(value) => f.write_str(&quote(value)),
            Data::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    let comma = if i == 0 { "" } else { "," };
                    write!(f, "{comma}{item}")?;
                }
                f.write_str("]")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Int,
    Float,
    Bool,
    String,
}

impl Kind {
    fn of(ty: Scalar) -> Kind {
        match ty {
            Scalar::F32 | Scalar::F64 => Kind::Float,
            Scalar::Bool => Kind::Bool,
            Scalar::String => Kind::String,
            _ => Kind::Int,
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Kind::Int => "a number",
            Kind::Float => "a float",
            Kind::Bool => "a bool",
            Kind::String => "a string",
        }
    }
}

/// A value inside an expression.
#[derive(Debug, Clone)]
pub enum Val {
    Int(i128),
    Float(f64),
    Bool(bool),
    String(String),
    List(Vec<Val>),
    /// Something whose type is known but whose value is not, such as a required
    /// field when checking a template alone.
    Unknown {
        kind: Kind,
        list: bool,
    },
}

type Conversion = Result<Val, String>;

impl Val {
    pub fn unknown(ty: ValueType) -> Val {
        Val::Unknown {
            kind: Kind::of(ty.scalar),
            list: ty.list,
        }
    }

    /// The type of a single value, or `None` for a list.
    pub fn kind(&self) -> Option<Kind> {
        match self {
            Val::Int(_) => Some(Kind::Int),
            Val::Float(_) => Some(Kind::Float),
            Val::Bool(_) => Some(Kind::Bool),
            Val::String(_) => Some(Kind::String),
            Val::Unknown { kind, list: false } => Some(*kind),
            Val::List(_) | Val::Unknown { list: true, .. } => None,
        }
    }

    pub fn describe(&self) -> &'static str {
        self.kind().map_or("a list", Kind::describe)
    }

    /// Whether the value and everything in it is known.
    pub fn is_known(&self) -> bool {
        match self {
            Val::Unknown { .. } => false,
            Val::List(items) => items.iter().all(Val::is_known),
            _ => true,
        }
    }

    /// Roughly how many bytes the value uses.
    pub fn size(&self) -> usize {
        size_of::<Val>()
            + match self {
                Val::String(text) => text.len(),
                Val::List(items) => items.iter().map(Val::size).sum(),
                _ => 0,
            }
    }

    /// Compares two known numbers of the same type.
    pub fn compare(&self, other: &Val) -> Option<Ordering> {
        match (self, other) {
            (Val::Int(a), Val::Int(b)) => a.partial_cmp(b),
            (Val::Float(a), Val::Float(b)) => a.partial_cmp(b),
            _ => None,
        }
    }

    /// Converts to a type, or explains why that is impossible.
    pub fn convert(self, ty: ValueType) -> Conversion {
        if ty.is_any() {
            return self.any();
        }
        let mismatch = |found: &str| Err(format!("expected `{ty}`, found {found}"));
        if ty.list {
            return match self {
                Val::List(items) => {
                    let ty = ValueType { list: false, ..ty };
                    let items: Result<_, _> = items.into_iter().map(|v| v.convert(ty)).collect();
                    items.map(Val::List)
                }
                Val::Unknown { kind, list: true } => {
                    if kind == Kind::of(ty.scalar)
                        || (kind, Kind::of(ty.scalar)) == (Kind::Int, Kind::Float)
                    {
                        Ok(Val::unknown(ty))
                    } else {
                        mismatch("a list of another type")
                    }
                }
                _ => mismatch("a single value"),
            };
        }
        let Some(kind) = self.kind() else {
            return mismatch("a list");
        };
        match (kind, Kind::of(ty.scalar)) {
            (from, to) if from == to => {}
            (Kind::Int, Kind::Float) => {}
            _ => return mismatch(kind.describe()),
        }
        match self {
            Val::Int(value) => convert_number(Number::Int(value), ty.scalar),
            Val::Float(value) => {
                let single = value as f32;
                convert_number(Number::Float { value, single }, ty.scalar)
            }
            Val::Unknown { .. } => Ok(Val::unknown(ty)),
            other => Ok(other),
        }
    }

    /// Checks that a field of type `any` can have this value.
    fn any(self) -> Conversion {
        match self {
            Val::Int(value) if value < i64::MIN.into() || value > u64::MAX.into() => {
                Err(format!("{value} does not fit in `i64` or `u64`"))
            }
            Val::List(items) => {
                let items = items.into_iter().map(|item| match item.kind() {
                    Some(_) => item.any(),
                    None => Err("lists cannot be nested".to_string()),
                });
                items.collect::<Result<_, _>>().map(Val::List)
            }
            other => Ok(other),
        }
    }

    /// The final form of a converted value, or `None` if part of it is unknown.
    pub fn data(&self, ty: ValueType) -> Option<Data> {
        Some(match self {
            Val::Int(value) => Data::Int(*value),
            Val::Float(value) if ty.scalar == Scalar::F32 => Data::F32(*value as f32),
            Val::Float(value) => Data::F64(*value),
            Val::Bool(value) => Data::Bool(*value),
            Val::String(value) => Data::String(value.clone()),
            Val::List(items) => {
                let items: Option<_> = items.iter().map(|item| item.data(ty)).collect();
                Data::List(items?)
            }
            Val::Unknown { .. } => return None,
        })
    }

    pub fn negate(self) -> Conversion {
        match self {
            Val::Int(value) => value.checked_neg().map(Val::Int).ok_or_else(overflow),
            Val::Float(value) => Ok(Val::Float(-value)),
            Val::Unknown {
                kind: Kind::Int | Kind::Float,
                list: false,
            } => Ok(self),
            _ => Err(format!("`-` cannot be used on {}", self.describe())),
        }
    }

    pub fn binary(op: BinaryOp, left: Val, right: Val) -> Conversion {
        let unknown = |kind| Ok(Val::Unknown { kind, list: false });
        let (left_kind, right_kind) = (left.kind(), right.kind());
        if op == BinaryOp::Add
            && (left_kind, right_kind) == (Some(Kind::String), Some(Kind::String))
        {
            return match (left, right) {
                (Val::String(left), Val::String(right)) => Ok(Val::String(left + &right)),
                _ => unknown(Kind::String),
            };
        }
        let float = match (left_kind, right_kind) {
            (Some(Kind::Int), Some(Kind::Int)) => false,
            (Some(Kind::Int | Kind::Float), Some(Kind::Int | Kind::Float)) => true,
            _ => {
                let symbol = match op {
                    BinaryOp::Add => "+",
                    BinaryOp::Sub => "-",
                    BinaryOp::Mul => "*",
                    BinaryOp::Div => "/",
                };
                let (left, right) = (left.describe(), right.describe());
                return Err(format!("`{symbol}` cannot be used on {left} and {right}"));
            }
        };
        let zero =
            matches!(right, Val::Int(0)) || matches!(right, Val::Float(value) if value == 0.0);
        if op == BinaryOp::Div && zero {
            return Err("division by zero".to_string());
        }
        if let (Val::Int(left), Val::Int(right)) = (&left, &right) {
            return match op {
                BinaryOp::Add => left.checked_add(*right),
                BinaryOp::Sub => left.checked_sub(*right),
                BinaryOp::Mul => left.checked_mul(*right),
                BinaryOp::Div => left.checked_div(*right),
            }
            .map(Val::Int)
            .ok_or_else(overflow);
        }
        let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) else {
            return unknown(if float { Kind::Float } else { Kind::Int });
        };
        let result = match op {
            BinaryOp::Add => left + right,
            BinaryOp::Sub => left - right,
            BinaryOp::Mul => left * right,
            BinaryOp::Div => left / right,
        };
        if !result.is_finite() {
            return Err("result is too large for a float".to_string());
        }
        Ok(Val::Float(result))
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Val::Int(value) => Some(*value as f64),
            Val::Float(value) => Some(*value),
            _ => None,
        }
    }
}

fn overflow() -> String {
    "integer overflow".to_string()
}

/// The limits of an integer type, or `None` for other types.
fn int_limits(ty: Scalar) -> Option<(i128, i128)> {
    Some(match ty {
        Scalar::U8 => (0, u8::MAX.into()),
        Scalar::U16 => (0, u16::MAX.into()),
        Scalar::U32 => (0, u32::MAX.into()),
        Scalar::U64 => (0, u64::MAX.into()),
        Scalar::I8 => (i8::MIN.into(), i8::MAX.into()),
        Scalar::I16 => (i16::MIN.into(), i16::MAX.into()),
        Scalar::I32 => (i32::MIN.into(), i32::MAX.into()),
        Scalar::I64 => (i64::MIN.into(), i64::MAX.into()),
        Scalar::F32 | Scalar::F64 | Scalar::Bool | Scalar::String | Scalar::Any => return None,
    })
}

/// Converts a number to a type, or explains why it cannot be converted.
pub fn convert_number(number: Number, ty: Scalar) -> Conversion {
    let name = ty.name();
    if let Some((min, max)) = int_limits(ty) {
        return match number {
            Number::Int(value) if (min..=max).contains(&value) => Ok(Val::Int(value)),
            Number::Int(value) => Err(format!("{value} does not fit in `{name}` ({min} to {max})")),
            Number::Float { .. } => Err(format!("expected `{name}`, found a float")),
        };
    }
    let (float, single) = match number {
        Number::Int(value) => (value as f64, value as f32),
        Number::Float { value, single } => (value, single),
    };
    match ty {
        Scalar::F64 => Ok(Val::Float(float)),
        // Rounded now, so that ranges and expressions see the stored value.
        Scalar::F32 if single.is_finite() => Ok(Val::Float(single.into())),
        Scalar::F32 => Err(format!("{float:?} does not fit in `f32`")),
        _ => Err(format!("expected `{name}`, found a number")),
    }
}
