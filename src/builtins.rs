//! The functions that are part of the language.
//!
//! To add one, add an entry to `FUNCTIONS` and a case to `tests/cases/check/ok`. The
//! result may depend only on the arguments. A file's own functions come first, so a
//! new entry never changes what an existing file means.
//!
//! `import` is not here, because it gives a block instead of a value. The parser
//! handles it.

use crate::ast::ValueType;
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

#[cfg(not(test))]
const FUNCTIONS: &[Builtin] = &[];

#[cfg(test)]
const FUNCTIONS: &[Builtin] = &[test::REPEAT];

pub fn all() -> impl Iterator<Item = &'static Builtin> {
    FUNCTIONS.iter()
}

pub fn find(name: &str) -> Option<&'static Builtin> {
    FUNCTIONS.iter().find(|function| function.name == name)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::ast::Scalar;

    const fn single(scalar: Scalar) -> ValueType {
        let list = false;
        ValueType { scalar, list }
    }

    /// Stands in for a real function, until there is one.
    pub const REPEAT: Builtin = Builtin {
        name: "repeat",
        params: &[
            ("text", single(Scalar::String)),
            ("times", single(Scalar::U8)),
        ],
        result: single(Scalar::String),
        description: "Repeats a text.",
        run: |args| match args {
            [Val::String(_), Val::Int(0)] => Err("`times` is 0".to_string()),
            [Val::String(text), Val::Int(times)] => {
                Ok(Val::String(text.repeat(usize::try_from(*times).unwrap())))
            }
            _ => unreachable!(),
        },
    };

    fn compile(template: &str, config: &str) -> String {
        match crate::compile(template, config) {
            Ok(text) => text.split_once('\n').unwrap().1.to_string(),
            Err(errors) => errors[0].to_string(),
        }
    }

    #[test]
    fn can_be_called_from_both_files() {
        let template = "string a = repeat(\"x\", 2); string b;";
        assert_eq!(
            compile(template, "b = repeat(a + \"y\", 2);"),
            "a=\"xx\";b=\"xxyxxy\""
        );
    }

    #[test]
    fn unknown_arguments_are_checked_by_type() {
        let template = "string a; string b = repeat(a, 2);";
        assert!(crate::check_template(&crate::parse_template(template).unwrap()).is_ok());
        let wrong = "string a; u8 b = repeat(a, 2);";
        let error = crate::check_template(&crate::parse_template(wrong).unwrap()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "1:18: `b`: expected `u8`, found a string"
        );
    }

    #[test]
    fn mistakes() {
        let cases = [
            ("repeat(\"x\")", "`repeat` takes 2 arguments, found 1"),
            (
                "repeat(\"x\", 256)",
                "argument `times` of `repeat`: 256 does not fit in `u8` (0 to 255)",
            ),
            ("repeat(\"x\", 0)", "in `repeat`: `times` is 0"),
        ];
        for (value, message) in cases {
            let error = compile("string a;", &format!("a = {value};"));
            assert!(error.ends_with(message), "{error}");
        }
    }

    #[test]
    fn editors_know_them() {
        let pos = |col| crate::Pos { line: 1, col };
        let mount = crate::Mount::default();
        let text = "x = repeat(\"x\", 2);";
        let found = crate::describe(text, pos(6), false, None, &mount).unwrap();
        assert_eq!(found.code, "string repeat(string text, u8 times)");
        assert_eq!(found.comment.unwrap(), "Repeats a text.");
        assert_eq!(crate::declarations(text, pos(6), false, None, &mount), []);
        let found = crate::suggest("x = ", pos(5), false, None, &mount);
        assert!(found.iter().any(|found| found.name == "repeat"));
    }

    #[test]
    fn a_files_own_functions_come_first() {
        let own = "string repeat(string x) { return x + \"!\"; }";
        assert_eq!(
            compile("string a;", &format!("local {own} a = repeat(\"x\");")),
            "a=\"x!\""
        );
        assert_eq!(
            compile(&format!("{own} string a;"), "a = repeat(\"x\");"),
            "a=\"x!\""
        );
        // A function that is private to the template does not hide it.
        assert_eq!(
            compile(&format!("local {own} string a;"), "a = repeat(\"x\", 2);"),
            "a=\"xx\""
        );
    }
}
