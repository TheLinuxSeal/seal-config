// Copyright (c) 2026 TheLinuxSeal
// SPDX-License-Identifier: MIT

use crate::Config;

/// Any value in a compiled file. Read it with `Config::get`.
#[derive(Debug, Clone)]
pub struct Value(pub(crate) Kind);

#[derive(Debug, Clone)]
pub(crate) enum Kind {
    Int(i128),
    /// The text of a finite float. Kept as text so that reading an `f32` never
    /// rounds twice.
    Float(String),
    Bool(bool),
    String(String),
    List(Vec<Value>),
    Object(Config),
}

impl Value {
    fn mismatch<T>(&self, expected: &str) -> Result<T, String> {
        let found = match &self.0 {
            Kind::Int(_) => "a number",
            Kind::Float(_) => "a float",
            Kind::Bool(_) => "a bool",
            Kind::String(_) => "a string",
            Kind::List(_) => "a list",
            Kind::Object(_) => "an object",
        };
        Err(format!("should be {expected}, but is {found}"))
    }
}

/// A type that `Config::get` can return.
pub trait FromValue<'a>: Sized {
    #[doc(hidden)]
    fn name() -> String;
    #[doc(hidden)]
    fn from_value(value: &'a Value) -> Result<Self, String>;
}

macro_rules! read_int {
    ($($ty:ident)*) => {$(
        impl FromValue<'_> for $ty {
            fn name() -> String {
                stringify!($ty).to_string()
            }

            fn from_value(value: &Value) -> Result<Self, String> {
                let Kind::Int(int) = value.0 else {
                    return value.mismatch(&Self::name());
                };
                $ty::try_from(int).map_err(|_| format!("is {int}, which does not fit in {}", Self::name()))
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

            fn from_value(value: &Value) -> Result<Self, String> {
                let text = match &value.0 {
                    Kind::Int(int) => return Ok(*int as $ty),
                    Kind::Float(text) => text,
                    _ => return value.mismatch(&Self::name()),
                };
                match text.parse::<$ty>() {
                    Ok(float) if float.is_finite() => Ok(float),
                    _ => Err(format!("is {text}, which does not fit in {}", Self::name())),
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

    fn from_value(value: &Value) -> Result<Self, String> {
        match value.0 {
            Kind::Bool(value) => Ok(value),
            _ => value.mismatch("bool"),
        }
    }
}

impl<'a> FromValue<'a> for &'a str {
    fn name() -> String {
        "string".to_string()
    }

    fn from_value(value: &'a Value) -> Result<Self, String> {
        match &value.0 {
            Kind::String(text) => Ok(text),
            _ => value.mismatch("string"),
        }
    }
}

impl FromValue<'_> for String {
    fn name() -> String {
        "string".to_string()
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        <&str>::from_value(value).map(str::to_string)
    }
}

impl<'a, T: FromValue<'a>> FromValue<'a> for Vec<T> {
    fn name() -> String {
        format!("{}[]", T::name())
    }

    fn from_value(value: &'a Value) -> Result<Self, String> {
        let Kind::List(items) = &value.0 else {
            return value.mismatch(&Self::name());
        };
        let read =
            |(i, item)| T::from_value(item).map_err(|message| format!("item {} {message}", i + 1));
        items.iter().enumerate().map(read).collect()
    }
}
