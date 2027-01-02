use sealconf::ast::*;
use sealconf::{MAX_NESTING, decode, parse_config, parse_template};
use std::fs;
use std::path::PathBuf;

/// Every `.slcf` and `.slcft` file in `tests/cases/<dir>`.
fn cases(dir: &str) -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cases")
        .join(dir);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == "slcf" || ext == "slcft")
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no cases in {}", dir.display());
    files
}

/// Parses a file and returns its error, if any.
fn error(kind: &str, src: &str) -> Option<String> {
    match kind {
        "template" => parse_template(src).err(),
        _ => parse_config(src).err(),
    }
    .map(|e| e.to_string())
}

#[test]
fn valid_files_parse() {
    for kind in ["template", "config"] {
        for file in cases(&format!("{kind}/ok")) {
            let src = fs::read_to_string(&file).unwrap();
            assert_eq!(error(kind, &src), None, "{}", file.display());
        }
    }
}

#[test]
fn invalid_files_give_expected_error() {
    for kind in ["template", "config"] {
        for file in cases(&format!("{kind}/err")) {
            let src = fs::read_to_string(&file).unwrap();
            let expected = fs::read_to_string(file.with_extension("expected")).unwrap();
            let actual = error(kind, &src).unwrap_or("no error".into());
            assert_eq!(actual, expected.trim_end(), "{}", file.display());
        }
    }
}

// Tree shapes, shown as text without positions

fn show_path(path: &Path) -> String {
    let segments: Vec<String> = path
        .segments
        .iter()
        .map(|segment| match segment {
            Segment::Key(key) => key.name.clone(),
            Segment::List(list) => {
                let mut keys: Vec<&str> = list.keys.iter().map(|key| key.name.as_str()).collect();
                keys.extend(list.star.then_some("*"));
                format!("[{}]", keys.join(","))
            }
        })
        .collect();
    segments.join(".")
}

fn show_config(stmts: &[ConfigStmt]) -> String {
    stmts
        .iter()
        .map(|stmt| match stmt {
            ConfigStmt::Assign { path, value } => {
                format!("{}={};", show_path(path), show_expr(value))
            }
            ConfigStmt::Local(_) | ConfigStmt::Function(_) => String::new(),
            ConfigStmt::Import(import) => format!("import({:?});", import.path),
            ConfigStmt::Block { path, body } => {
                format!("{}{{{}}}", show_path(path), show_config(body))
            }
        })
        .collect()
}

fn show_expr(expr: &Expr) -> String {
    match &expr.kind {
        ExprKind::Number(Number::Int(n)) => n.to_string(),
        ExprKind::Number(Number::Float { value, .. }) => format!("{value:?}"),
        ExprKind::String(s) => format!("{s:?}"),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::CurrentKey => "$key".into(),
        ExprKind::Ref(keys) => {
            let keys: Vec<&str> = keys.iter().map(|key| key.name.as_str()).collect();
            keys.join(".")
        }
        ExprKind::Objects(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| format!("{{{}}}", show_config(&item.body)))
                .collect();
            format!("[{}]", items.join(","))
        }
        ExprKind::List(items) => {
            let items: Vec<String> = items.iter().map(show_expr).collect();
            format!("[{}]", items.join(","))
        }
        ExprKind::Call(name, args) => {
            let args: Vec<String> = args.iter().map(show_expr).collect();
            format!("{}({})", name.name, args.join(","))
        }
        ExprKind::Neg(inner) => format!("(-{})", show_expr(inner)),
        ExprKind::Chain(first, rest) => rest.iter().fold(show_expr(first), |left, (op, right)| {
            let op = match op.kind {
                BinaryOp::Add => '+',
                BinaryOp::Sub => '-',
                BinaryOp::Mul => '*',
                BinaryOp::Div => '/',
            };
            format!("({left}{op}{})", show_expr(right))
        }),
    }
}

fn config(src: &str) -> String {
    show_config(&parse_config(src).unwrap())
}

#[test]
fn imports_are_blocks() {
    let cases = [
        ("import(\"./a\");", "import(\"./a\");"),
        ("a.b = import(\"../a b\");", "a.b{import(\"../a b\");}"),
        ("a { import(\"./a\") }", "a{import(\"./a\");}"),
        ("a = [import(\"./a\"), {},];", "a=[{import(\"./a\");},{}];"),
        ("a = [{}, import(\"./a\")];", "a=[{},{import(\"./a\");}];"),
        // Only a name, unless a parenthesis follows.
        ("import = 1; a = import;", "import=1;a=import;"),
        (
            "import.x { import = [import]; }",
            "import.x{import=[import];}",
        ),
    ];
    for (src, expected) in cases {
        assert_eq!(config(src), expected);
    }
}

fn expr(src: &str) -> String {
    let stmts = parse_template(&format!("x = {src};")).unwrap();
    let [
        TemplateStmt {
            kind: TemplateStmtKind::Assign { value, .. },
            ..
        },
    ] = stmts.as_slice()
    else {
        panic!("expected one assignment, got {stmts:?}");
    };
    show_expr(value)
}

#[test]
fn config_values() {
    assert_eq!(
        config(r#"a=(-1); b=0xff; c=1e3; d="\u{41}\n"; e=[true,-2.5]; f.[x,"y z"].g=""; "#),
        r#"a=(-1);b=255;c=1000.0;d="A\n";e=[true,(-2.5)];f.[x,y z].g="";"#
    );
}

#[test]
fn compact_and_spaced_forms_are_equal() {
    let spaced = "a = 1;\nb = {\n  c = { d = 2; };\n  e = 3; // note\n}\nf = 4;\n";
    let compact = "a=1;b{c{d=2}e=3}f=4";
    assert_eq!(config(spaced), config(compact));
    let spaced = "a = [\n  { b = 1; },\n  { c = [ 2, 3, ] },\n  {},\n];\nd = 4;\n";
    assert_eq!(config(spaced), config("a=[{b=1},{c=[2,3]},{}];d=4"));
}

#[test]
fn operator_precedence() {
    assert_eq!(expr("1 + 2 * 3 - 4"), "((1+(2*3))-4)");
    assert_eq!(expr("8 / 4 / 2"), "((8/4)/2)");
    assert_eq!(expr("-(a.b + 1) * -2"), "((-(a.b+1))*(-2))");
    assert_eq!(expr(r#"["a" + $key, true]"#), r#"[("a"+$key),true]"#);
}

#[test]
fn field_parts() {
    let stmts = parse_template("u8[] a.[b, *] = [1] each in -1..2.5;").unwrap();
    let TemplateStmtKind::Field {
        ty,
        optional: false,
        path,
        default,
        limit: Some(limit),
    } = &stmts[0].kind
    else {
        panic!("expected a field");
    };
    assert_eq!(
        *ty,
        ValueType {
            scalar: Scalar::U8,
            list: true
        }
    );
    assert_eq!(show_path(path), "a.[b,*]");
    assert_eq!(show_expr(default.as_ref().unwrap()), "[1]");
    assert!(limit.each);
    let max = Number::Float {
        value: 2.5,
        single: 2.5,
    };
    assert_eq!(limit.allowed, Allowed::Range(Number::Int(-1), max));
}

#[test]
fn allowed_values() {
    let limit = |text: &str| match parse_template(text).unwrap().remove(0).kind {
        TemplateStmtKind::Field { limit, .. } => limit,
        _ => panic!("expected a field"),
    };
    let found = limit("string a in [\"b\", -1,];").unwrap();
    let Allowed::Values(values) = found.allowed else {
        panic!("expected values");
    };
    let values: Vec<Literal> = values.into_iter().map(|(value, _)| value).collect();
    let expected = [
        Literal::String("b".into()),
        Literal::Number(Number::Int(-1)),
    ];
    assert_eq!(values, expected);

    // `each` is also an ordinary name.
    assert!(!limit("u8 each in 0..3;").unwrap().each);
    assert!(!limit("u8 a = each in 0..3;").unwrap().each);
    assert!(limit("u8[] each each in 0..3;").unwrap().each);
    assert!(limit("u8[] a = each each in 0..3;").unwrap().each);
    assert_eq!(limit("u8 a = each;"), None);
}

#[test]
fn invalid_utf8_has_a_position() {
    assert_eq!(
        decode(b"a = 1;\nb\xff").unwrap_err().to_string(),
        "2:2: file is not valid UTF-8"
    );
}

// Hostile input

#[test]
fn nesting_is_limited() {
    let blocks = |n: usize| "a{".repeat(n) + &"}".repeat(n);
    assert!(parse_config(&blocks(MAX_NESTING)).is_ok());
    assert!(parse_config(&blocks(MAX_NESTING + 1)).is_err());
    assert!(parse_template(&blocks(MAX_NESTING)).is_ok());
    for open in ["a{", "x=(", "x=["] {
        let src = open.to_string() + &open[open.len() - 1..].repeat(200_000);
        assert!(parse_template(&src).is_err());
    }
}

#[test]
fn long_chains_do_not_overflow_the_stack() {
    let src = format!("x = 1{};", " + 1".repeat(200_000));
    assert!(parse_template(&src).is_ok());
}

/// Randomly damages the valid files; the parser must never panic.
#[test]
fn damaged_files_do_not_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let pieces: Vec<char> = "{}[]().,;=*+-/$\"\\ \n0x9eé_au8".chars().collect();
    for file in [cases("template/ok"), cases("config/ok")].concat() {
        let original: Vec<char> = fs::read_to_string(&file).unwrap().chars().collect();
        for _ in 0..2_000 {
            let mut chars = original.clone();
            for _ in 0..=random(4) {
                let at = random(chars.len() + 1);
                match random(3) {
                    0 => chars.truncate(at),
                    1 => chars.insert(at, pieces[random(pieces.len())]),
                    _ if at < chars.len() => chars[at] = pieces[random(pieces.len())],
                    _ => {}
                }
            }
            let src: String = chars.into_iter().collect();
            let _ = parse_template(&src);
            let _ = parse_config(&src);
        }
    }
}
