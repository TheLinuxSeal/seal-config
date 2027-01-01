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
use crate::types::Val;

pub const IMPORT: &str = "import";

pub struct Builtin {
    pub name: &'static str,
    pub params: &'static [(&'static str, ValueType)],
    pub result: ValueType,
    /// For editors.
    pub description: &'static str,
    /// Gets one value for each parameter, already converted to its type. The result
    /// must have the type `result`.
    pub run: fn(&[Val]) -> Result<Val, String>,
}

const TEXT: ValueType = single(Scalar::String);
const TEXTS: ValueType = ValueType {
    scalar: Scalar::String,
    list: true,
};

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
];

// The arguments already have the types of the parameters.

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
        ];
        for (value, result) in cases {
            let found = compile("string a;", &format!("a = {value};"));
            assert_eq!(found, format!("a=\"{result}\""), "{value}");
        }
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
        for (value, message) in cases {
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
