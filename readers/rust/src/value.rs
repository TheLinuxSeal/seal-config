// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT

use crate::Config;

/// What a value is, as `Config::kind` returns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// From the `i64` minimum to the `u64` maximum. It can also be read as a float.
    Int,
    Float,
    Bool,
    String,
    List,
    Object,
}

/// Any value in a compiled file. Read it with `Config::get`.
#[derive(Debug, Clone)]
pub struct Value(pub(crate) Data);

#[derive(Debug, Clone)]
pub(crate) enum Data {
    Int(i128),
    /// The text of a finite float. Kept as text so that reading an `f32` never
    /// rounds twice.
    Float(String),
    Bool(bool),
    String(String),
    List(Vec<Value>),
    Object(Config),
}

/// Why a value does not fit a type.
#[derive(Debug)]
pub struct Mismatch {
    /// Which item of a list does not fit, if it is only one of them.
    pub item: Option<usize>,
    pub message: String,
}

impl Mismatch {
    fn new(message: String) -> Self {
        Mismatch {
            item: None,
            message,
        }
    }
}

impl Value {
    pub(crate) fn kind(&self) -> Kind {
        match &self.0 {
            Data::Int(_) => Kind::Int,
            Data::Float(_) => Kind::Float,
            Data::Bool(_) => Kind::Bool,
            Data::String(_) => Kind::String,
            Data::List(_) => Kind::List,
            Data::Object(_) => Kind::Object,
        }
    }

    /// Its kind, for messages.
    pub(crate) fn describe(&self) -> &'static str {
        match self.kind() {
            Kind::Int => "a number",
            Kind::Float => "a float",
            Kind::Bool => "a bool",
            Kind::String => "a string",
            Kind::List => "a list",
            Kind::Object => "an object",
        }
    }

    fn mismatch<T>(&self, expected: &str) -> Result<T, Mismatch> {
        Err(Mismatch::new(match &self.0 {
            Data::Object(_) => "is an object, not a value".to_string(),
            _ => format!("should be {expected}, but is {}", self.describe()),
        }))
    }
}

/// A type that `Config::get` can return.
pub trait FromValue<'a>: Sized {
    #[doc(hidden)]
    fn name() -> String;
    #[doc(hidden)]
    fn from_value(value: &'a Value) -> Result<Self, Mismatch>;
}

macro_rules! read_int {
    ($($ty:ident)*) => {$(
        impl FromValue<'_> for $ty {
            fn name() -> String {
                stringify!($ty).to_string()
            }

            fn from_value(value: &Value) -> Result<Self, Mismatch> {
                let Data::Int(int) = value.0 else {
                    return value.mismatch(&Self::name());
                };
                $ty::try_from(int).map_err(|_| {
                    let name = Self::name();
                    Mismatch::new(format!("is {int}, which does not fit in {name}"))
                })
            }
        }
    )*};
}
read_int!(u8 u16 u32 u64 i8 i16 i32 i64);

macro_rules! read_float {
    ($($ty:ident)*) => {$(
        impl FromValue<'_> for $ty {
            fn name() -> String {
                stringify!($ty).to_string()
            }

            fn from_value(value: &Value) -> Result<Self, Mismatch> {
                let text = match &value.0 {
                    Data::Int(int) => return Ok(*int as $ty),
                    Data::Float(text) => text,
                    _ => return value.mismatch(&Self::name()),
                };
                match text.parse::<$ty>() {
                    Ok(float) if float.is_finite() => Ok(float),
                    _ => {
                        let name = Self::name();
                        Err(Mismatch::new(format!("is {text}, which does not fit in {name}")))
                    }
                }
            }
        }
    )*};
}
read_float!(f32 f64);

impl FromValue<'_> for bool {
    fn name() -> String {
        "bool".to_string()
    }

    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        match value.0 {
            Data::Bool(value) => Ok(value),
            _ => value.mismatch("bool"),
        }
    }
}

impl<'a> FromValue<'a> for &'a str {
    fn name() -> String {
        "string".to_string()
    }

    fn from_value(value: &'a Value) -> Result<Self, Mismatch> {
        match &value.0 {
            Data::String(text) => Ok(text),
            _ => value.mismatch("string"),
        }
    }
}

impl FromValue<'_> for String {
    fn name() -> String {
        "string".to_string()
    }

    fn from_value(value: &Value) -> Result<Self, Mismatch> {
        <&str>::from_value(value).map(str::to_string)
    }
}

impl<'a, T: FromValue<'a>> FromValue<'a> for Vec<T> {
    fn name() -> String {
        format!("{}[]", T::name())
    }

    fn from_value(value: &'a Value) -> Result<Self, Mismatch> {
        let Data::List(items) = &value.0 else {
            return value.mismatch(&Self::name());
        };
        let read = |(i, item)| {
            T::from_value(item).map_err(|mismatch| Mismatch {
                item: Some(i),
                ..mismatch
            })
        };
        items.iter().enumerate().map(read).collect()
    }
}
