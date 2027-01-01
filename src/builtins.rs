//! The functions that are part of the language.
//!
//! To add one, add an entry to `FUNCTIONS` and a case to `tests/cases/check/ok`. The
//! result may depend only on the arguments. A file's own functions come first, so a
//! new entry never changes what an existing file means.
//!
//! `import` is not here, because it gives a block instead of a value. The parser
//! handles it.

use crate::ast::{Scalar, ValueType};
use crate::eval::MAX_WORK;
use crate::types::{Kind, Val};
use std::cmp::Ordering;
use std::fmt;

pub const IMPORT: &str = "import";

/// What a parameter accepts, or what a function returns.
#[derive(Clone, Copy)]
pub enum Type {
    /// Converted to this type, as in functions that files define.
    Is(ValueType),
    // The rest accept several types, and do not convert the value.
    TextOrList,
    IntOrBool,
    /// As a result, this is a float if any argument is.
    Number,
}

impl Type {
    /// Checks an argument for a type that does not convert it.
    pub fn check(self, value: &Val) -> Result<(), String> {
        let kind = value.kind();
        let (fits, expected) = match self {
            Type::Is(_) => return Ok(()),
            Type::TextOrList => (
                matches!(kind, None | Some(Kind::String)),
                "a string or a list",
            ),
            Type::IntOrBool => (
                matches!(kind, Some(Kind::Int | Kind::Bool)),
                "an integer or a bool",
            ),
            Type::Number => (matches!(kind, Some(Kind::Int | Kind::Float)), "a number"),
        };
        match fits {
            true => Ok(()),
            false => Err(format!("expected {expected}, found {}", value.describe())),
        }
    }
}

/// For editors.
impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Type::Is(ty) => write!(f, "{ty}"),
            Type::TextOrList => f.write_str("string or list"),
            Type::IntOrBool => f.write_str("integer or bool"),
            Type::Number => f.write_str("number"),
        }
    }
}

pub struct Builtin {
    pub name: &'static str,
    pub params: &'static [(&'static str, Type)],
    pub result: Type,
    /// For editors.
    pub description: &'static str,
    /// Gets one value for each parameter, which fits its type. The result must have the
    /// type `result`.
    pub run: fn(&[Val]) -> Result<Val, String>,
}

impl Builtin {
    /// The result for arguments of which only the types are known.
    pub fn unknown_result(&self, args: &[Val]) -> Val {
        match self.result {
            Type::Is(ty) => Val::unknown(ty),
            Type::Number if args.iter().any(|arg| arg.kind() == Some(Kind::Float)) => {
                Val::unknown(single(Scalar::F64))
            }
            _ => Val::unknown(single(Scalar::I64)),
        }
    }
}

const TEXT: Type = Type::Is(single(Scalar::String));
const TEXTS: Type = Type::Is(ValueType {
    scalar: Scalar::String,
    list: true,
});

const fn single(scalar: Scalar) -> ValueType {
    let list = false;
    ValueType { scalar, list }
}

const FUNCTIONS: &[Builtin] = &[
    Builtin {
        name: "upper",
        params: &[("text", TEXT)],
        result: TEXT,
        description: "Changes every letter to upper case.",
        run: |args| Ok(Val::String(string(&args[0]).to_uppercase())),
    },
    Builtin {
        name: "lower",
        params: &[("text", TEXT)],
        result: TEXT,
        description: "Changes every letter to lower case.",
        run: |args| Ok(Val::String(string(&args[0]).to_lowercase())),
    },
    Builtin {
        name: "join",
        params: &[("items", TEXTS), ("separator", TEXT)],
        result: TEXT,
        description: "Combines the items of a list, with the separator between them.",
        run: |args| {
            let items: Vec<&str> = list(&args[0]).iter().map(string).collect();
            let separator = string(&args[1]);
            // Two short values can give a very long one.
            let between = separator
                .len()
                .saturating_mul(items.len().saturating_sub(1));
            let size: usize = items.iter().map(|item| item.len()).sum();
            if size.saturating_add(between) > MAX_WORK {
                return Err("the result is too long".to_string());
            }
            Ok(Val::String(items.join(separator)))
        },
    },
    Builtin {
        name: "text",
        params: &[("value", Type::IntOrBool)],
        result: TEXT,
        description: "Converts an integer or a bool to a string.",
        run: |args| match &args[0] {
            Val::Int(value) => Ok(Val::String(value.to_string())),
            Val::Bool(value) => Ok(Val::String(value.to_string())),
            _ => unreachable!("not an integer or a bool"),
        },
    },
    Builtin {
        name: "length",
        params: &[("value", Type::TextOrList)],
        result: Type::Is(single(Scalar::U64)),
        description: "Counts the characters of a string, or the items of a list.",
        run: |args| {
            let length = match &args[0] {
                Val::String(text) => text.chars().count(),
                value => list(value).len(),
            };
            Ok(Val::Int(length as i128))
        },
    },
    Builtin {
        name: "min",
        params: &[("a", Type::Number), ("b", Type::Number)],
        result: Type::Number,
        description: "The smaller of two numbers.",
        run: |args| Ok(pick(args, Ordering::Less)),
    },
    Builtin {
        name: "max",
        params: &[("a", Type::Number), ("b", Type::Number)],
        result: Type::Number,
        description: "The larger of two numbers.",
        run: |args| Ok(pick(args, Ordering::Greater)),
    },
];

/// The second number if it compares to the first in this way, or else the first. Both
/// become floats if one is, as with operators.
fn pick(args: &[Val], wanted: Ordering) -> Val {
    let (mut a, mut b) = (args[0].clone(), args[1].clone());
    if a.kind() != b.kind() {
        (a, b) = match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (Val::Float(a), Val::Float(b)),
            _ => unreachable!("not numbers"),
        };
    }
    if b.compare(&a) == Some(wanted) { b } else { a }
}

// The arguments already fit the types of the parameters.

fn string(value: &Val) -> &str {
    match value {
        Val::String(text) => text,
        _ => unreachable!("not a string"),
    }
}

fn list(value: &Val) -> &[Val] {
    match value {
        Val::List(items) => items,
        _ => unreachable!("not a list"),
    }
}

pub fn all() -> impl Iterator<Item = &'static Builtin> {
    FUNCTIONS.iter()
}

pub fn find(name: &str) -> Option<&'static Builtin> {
    FUNCTIONS.iter().find(|function| function.name == name)
}

#[cfg(test)]
mod test {
    use super::all;

    fn compile(template: &str, config: &str) -> String {
        match crate::compile(template, config) {
            Ok(text) => text.split_once('\n').unwrap().1.to_string(),
            Err(errors) => errors[0].to_string(),
        }
    }

    #[test]
    fn can_be_called_from_both_files() {
        let template = "string a = upper(\"x\"); string b;";
        assert_eq!(
            compile(template, "b = lower(a + \"Y\");"),
            "a=\"X\";b=\"xy\""
        );
    }

    #[test]
    fn results() {
        let cases = [
            ("upper(\"Straße 1é\")", "STRASSE 1É"),
            ("lower(\"ÀB ΟΔΟΣ\")", "àb οδος"),
            ("upper(\"\")", ""),
            ("join([\"a\", \"b\", \"c\"], \", \")", "a, b, c"),
            ("join([\"a\"], \", \")", "a"),
            ("join([\"\", \"\"], \"-\")", "-"),
            ("join([], \", \")", ""),
            ("text(-5) + text(0x10) + text(true)", "-516true"),
            ("text(length(\"né😀\")) + text(length(\"\"))", "30"),
            ("text(length([1, 2,])) + text(length([]))", "20"),
            ("text(min(2, -3)) + text(max(2, -3))", "-32"),
        ];
        for (value, result) in cases {
            let found = compile("string a;", &format!("a = {value};"));
            assert_eq!(found, format!("a=\"{result}\""), "{value}");
        }
    }

    #[test]
    fn numbers() {
        let cases = [
            ("min(1.5, 2)", "1.5"),
            ("max(1.5, 2)", "2.0"),
            ("min(1, 1)", "1.0"),
            ("max(0.5, -7)", "0.5"),
            ("max(length([0.5]), 0)", "1.0"),
            // Both are larger than any integer type.
            (
                "min(0xFFFFFFFFFFFFFFFFFF, 0xFFFFFFFFFFFFFFFFFE) - 0xFFFFFFFFFFFFFFFFFD",
                "1.0",
            ),
        ];
        for (value, result) in cases {
            let found = compile("f64 a;", &format!("a = {value};"));
            assert_eq!(found, format!("a={result}"), "{value}");
        }
        assert_eq!(
            compile("u8 a; u8 b = min(a, 9) + 1;", "a = 12;"),
            "a=12;b=10"
        );
    }

    #[test]
    fn unknown_arguments_are_checked_by_type() {
        let check = |text: &str| {
            let error = crate::check_template(&crate::parse_template(text).unwrap());
            error.map_err(|error| error.to_string())
        };
        assert_eq!(check("string[] a; string b = join(a, \", \");"), Ok(()));
        assert_eq!(
            check("string a; u8 b = upper(a);"),
            Err("1:18: `b`: expected `u8`, found a string".to_string())
        );
        let float = Err("`c`: expected `u8`, found a float".to_string());
        for (text, expected) in [
            ("u8 a; u8[] b; u8 c = max(a, length(b));", Ok(())),
            ("f32 a; u8 b; u8 c = max(a, b);", float.clone()),
            ("f32 a; u8 b; u8 c = min(1, a);", float),
            ("u8 a; string c = text(a);", Ok(())),
        ] {
            let found = check(text).map_err(|e| e.split_once(": ").unwrap().1.to_string());
            assert_eq!(found, expected, "{text}");
        }
        assert_eq!(
            check("f32 a; string c = text(a);"),
            Err(
                "1:24: argument `value` of `text`: expected an integer or a bool, found a float"
                    .to_string()
            )
        );
    }

    #[test]
    fn mistakes() {
        let cases = [
            ("upper()", "`upper` takes 1 argument, found 0"),
            (
                "upper(1)",
                "argument `text` of `upper`: expected `string`, found a number",
            ),
            (
                "join([1], \"\")",
                "argument `items` of `join`: expected `string`, found a number",
            ),
        ];
        let more = [
            (
                "length(5)",
                "argument `value` of `length`: expected a string or a list, found a number",
            ),
            (
                "text(1.5)",
                "argument `value` of `text`: expected an integer or a bool, found a float",
            ),
            (
                "min(1, \"2\")",
                "argument `b` of `min`: expected a number, found a string",
            ),
            (
                "max([1], 2)",
                "argument `a` of `max`: expected a number, found a list",
            ),
            ("max(1)", "`max` takes 2 arguments, found 1"),
        ];
        for (value, message) in cases.into_iter().chain(more) {
            let error = compile("string a;", &format!("a = {value};"));
            assert!(error.ends_with(message), "{error}");
        }

        // Each of these is small enough, but not the result.
        let mut config = "local string s0 = \"0123456789abcdef\"; local string[] l = [".to_string();
        config += &"\"\",".repeat(20_000);
        config += "];";
        for i in 1..=12 {
            let p = i - 1;
            config += &format!("local string s{i} = s{p} + s{p};");
        }
        let error = compile("string a;", &format!("{config} a = join(l, s12);"));
        assert!(
            error.ends_with("in `join`: the result is too long"),
            "{error}"
        );
    }

    #[test]
    fn editors_know_them() {
        let pos = |col| crate::Pos { line: 1, col };
        let mount = crate::Mount::default();
        let text = "x = join([], \"\");";
        let found = crate::describe(text, pos(6), false, None, &mount).unwrap();
        assert_eq!(found.code, "string join(string[] items, string separator)");
        assert!(found.comment.unwrap().starts_with("Combines"));
        for (text, code) in [
            ("x = length([]);", "u64 length(string or list value)"),
            ("x = min(1, 2);", "number min(number a, number b)"),
            ("x = text(1);", "string text(integer or bool value)"),
        ] {
            let found = crate::describe(text, pos(6), false, None, &mount).unwrap();
            assert_eq!(found.code, code);
        }
        assert_eq!(crate::declarations(text, pos(6), false, None, &mount), []);
        let found = crate::suggest("x = ", pos(5), false, None, &mount);
        for function in all() {
            assert!(found.iter().any(|found| found.name == function.name));
        }
    }

    #[test]
    fn a_files_own_functions_come_first() {
        let own = "string upper(string x) { return x + \"!\"; }";
        assert_eq!(
            compile("string a;", &format!("local {own} a = upper(\"x\");")),
            "a=\"x!\""
        );
        assert_eq!(
            compile(&format!("{own} string a;"), "a = upper(\"x\");"),
            "a=\"x!\""
        );
        // A function that is private to the template does not hide it.
        assert_eq!(
            compile(&format!("local {own} string a;"), "a = upper(\"x\");"),
            "a=\"X\""
        );
    }
}
