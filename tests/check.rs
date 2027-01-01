use sealconf::{
    ConfigFiles, Diagnostic, Format, MAX_NESTING, Source, check_template, compile, export, load,
    parse_config, parse_template, resolve,
};
use std::fs;
use std::path::PathBuf;

/// Every case directory in `tests/cases/check/<dir>`, with its two sources.
fn cases(dir: &str) -> Vec<(PathBuf, String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cases/check")
        .join(dir);
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    let read = |path: PathBuf| {
        let template = fs::read_to_string(path.join("template.slcft")).unwrap();
        let config = fs::read_to_string(path.join("config.slcf")).unwrap();
        (path, template, config)
    };
    paths.into_iter().map(read).collect()
}

fn show(errors: Vec<Diagnostic>) -> String {
    let lines: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    lines.join("\n")
}

/// Compiles, and returns the output without its header.
fn body(template: &str, config: &str) -> Result<String, String> {
    let output = compile(template, config).map_err(show)?;
    let (header, body) = output.split_once('\n').unwrap();
    assert!(header.starts_with("//sealconf 1 "));
    Ok(body.to_string())
}

/// Every valid case must also survive being compiled again.
#[test]
fn valid_cases_compile() {
    for (path, template, config) in cases("ok") {
        let output = body(&template, &config);
        if let Ok(expected) = fs::read_to_string(path.join("expected")) {
            let expected = expected.strip_suffix('\n').unwrap();
            assert_eq!(output.as_deref(), Ok(expected), "{}", path.display());
        }
        let output = output.unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            body(&template, &output).as_ref(),
            Ok(&output),
            "{}",
            path.display()
        );
    }
}

#[test]
fn header_hash() {
    // SHA-256(SHA-256("") || SHA-256(""))
    let expected = "2dba5dbc339e7316aea2683faf839c1b7b1ee2313db792112588118df066aa35";
    assert_eq!(
        compile("", "").unwrap(),
        format!("//sealconf 1 {expected}\n")
    );
}

#[test]
fn invalid_cases_give_expected_errors() {
    for (path, template, config) in cases("err") {
        let expected = fs::read_to_string(path.join("expected")).unwrap();
        let actual = compile(&template, &config)
            .err()
            .map(show)
            .unwrap_or("no error".into());
        assert_eq!(actual, expected.trim_end(), "{}", path.display());
    }
}

#[test]
fn most_specific_default_wins_in_any_order() {
    let rules = [
        "obj p.[a, b, c] { u8 x = 0; }",
        "p.[a, b].x = 1;",
        "p.a.x = 2;",
    ];
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0], [2, 0, 1]] {
        let template = order.map(|i| rules[i]).concat();
        assert_eq!(body(&template, "").unwrap(), "p{a{x=2}b{x=1}c{x=0}}");
    }
}

#[test]
fn output_order() {
    // Fields as in the template; listed keys, then added keys sorted.
    let template = "u8 z = 0; obj p.[y, x, *] { u8 n = 0; u8 m = 0; } u8 a = 0;";
    let config = "a = 1; p.c.m = 2; p.b {} p.x.n = 3;";
    assert_eq!(
        body(template, config).unwrap(),
        "z=0;p{y{n=0;m=0}x{n=3;m=0}b{n=0;m=0}c{n=0;m=2}}a=1"
    );
}

#[test]
fn exports_leave_out_unset_fields() {
    let (template, config) = ("string? a; obj o { u8? b; } u8[]? c;", "c = [1];");
    let expected = [
        (Format::Json, "{\n  \"o\": {},\n  \"c\": [1]\n}\n"),
        (Format::Yaml, "o: {}\nc: [1]\n"),
        (Format::Toml, "c = [1]\n\n[o]\n"),
        (Format::Nix, "{\n  o = { };\n  c = [ 1 ];\n}\n"),
    ];
    for (format, expected) in expected {
        let text = export(&load(template, config).unwrap(), format)
            .unwrap()
            .text;
        assert!(text.ends_with(expected), "{text}");
        assert!(!text.contains("null"), "{text}");
    }
}

#[test]
fn exports_of_lists_of_objects() {
    let template = "
        obj[] a { u8? x; obj[]? b { u8 y; } obj c { u8? z; } }
        obj o { obj[] e { u8 x; } }
    ";
    let config = "a = [{ x = 1; b = [{ y = 2; }]; c.z = 3; }, {}]; o.e = [];";
    let root = load(template, config).unwrap();
    let expected = [
        (
            Format::Yaml,
            "a:
  - x: 1
    b:
      - \"y\": 2
    c:
      z: 3
  - c: {}
o:
  e: []
",
        ),
        (
            Format::Toml,
            "
[[a]]
x = 1

[[a.b]]
y = 2

[a.c]
z = 3

[[a]]

[a.c]

[o]
e = []
",
        ),
        (
            Format::Json,
            r#"{
  "a": [
    {
      "x": 1,
      "b": [
        {
          "y": 2
        }
      ],
      "c": {
        "z": 3
      }
    },
    {
      "c": {}
    }
  ],
  "o": {
    "e": []
  }
}
"#,
        ),
        (
            Format::Nix,
            "{
  a = [
    {
      x = 1;
      b = [
        {
          y = 2;
        }
      ];
      c = {
        z = 3;
      };
    }
    {
      c = { };
    }
  ];
  o = {
    e = [ ];
  };
}
",
        ),
    ];
    for (format, expected) in expected {
        let text = export(&root, format).unwrap().text;
        assert!(text.ends_with(expected), "{text}");
    }
    let root = load(
        "obj[] a { u64 x; }",
        "a = [{ x = 1; }, { x = 0xffffffffffffffff; }];",
    )
    .unwrap();
    let errors = export(&root, Format::Toml).unwrap_err();
    assert!(errors[0].starts_with("`a.1.x`: "), "{errors:?}");
}

#[test]
fn lists_of_objects_have_limits() {
    // Each level is one pair of brackets and one of braces.
    let nested = |levels: usize| {
        let template = "obj[] a { ".repeat(levels) + "u8 x;" + &"}".repeat(levels);
        let config = "a = [{ ".repeat(levels) + "x = 1;" + &"}]".repeat(levels);
        body(&template, &config)
    };
    assert!(nested(63).unwrap().contains("x=1"));
    assert!(
        nested(64)
            .unwrap_err()
            .contains("nested more than 128 levels")
    );

    // The items of a list share the limit on fields with everything else.
    let template = "obj[] a { obj p.[*] { obj q.[*] { u8 x = 0; } } }";
    let keys: Vec<String> = (0..700).map(|i| format!("k{i}")).collect();
    let keys = keys.join(",");
    let item = format!("{{ p.[{keys}].q.[{keys}] {{}} }}");
    let error = body(template, &format!("a = [{item}, {item}, {item}];")).unwrap_err();
    assert!(error.contains("more than 1000000 fields"), "{error}");
}

#[test]
fn json_export() {
    let template = r#"
        u64 big; i64 low; f32 f; f64[] floats; bool b; string s;
        obj p.[*] { u8 x = 1; string[] tags = []; }
        obj none.[*] { u8 x; }
    "#;
    let config = r#"
        big = 9007199254740992; low = -9007199254740991; f = 0.1;
        floats = [1, 1e16, 1.5e-7, -0.0]; b = true;
        s = "q\"\\\n\r\t\u{1}/é";
        p."a \"b\"".tags = ["x", "y"];
    "#;
    let json = export(&load(template, config).map_err(show).unwrap(), Format::Json).unwrap();
    let expected = r#"{
  "big": 9007199254740992,
  "low": -9007199254740991,
  "f": 0.1,
  "floats": [1.0, 1.0e+16, 1.5e-7, -0.0],
  "b": true,
  "s": "q\"\\\n\r\t\u0001/é",
  "p": {
    "a \"b\"": {
      "x": 1,
      "tags": ["x", "y"]
    }
  },
  "none": {}
}
"#;
    assert_eq!(json.text, expected);
    let warning = "`big`: many JSON readers cannot store 9007199254740992 exactly";
    assert_eq!(json.warnings, [warning]);
    assert_eq!(
        export(&load("", "").unwrap(), Format::Json).unwrap().text,
        "{}\n"
    );
}

const TRICKY_TEMPLATE: &str = r#"
    obj group { obj inner { u8 x = 1; } u8 after = 2; }
    i64 low; f64[] floats; string s; bool b = true;
    obj p.[*] { i8[] list = []; }
    obj none.[*] { u8 x; }
"#;
const TRICKY_CONFIG: &str = r#"
    low = -9223372036854775808; floats = [1, 1e16, -1.5e-7, -0.0];
    s = "q\"\\\n\r\t\u{1}\u{7f}\u{85}\u{2028}${x} $${y} é";
    p.no.list = [1, -2]; p."or" {} p."a.b ${c}" {}
"#;

fn tricky(format: Format) -> String {
    let root = load(TRICKY_TEMPLATE, TRICKY_CONFIG).map_err(show).unwrap();
    export(&root, format).unwrap().text
}

#[test]
fn yaml_export() {
    let expected = r#"# Generated by sealconf. Edit the config instead of this file.
group:
  inner:
    x: 1
  after: 2
low: -9223372036854775808
floats: [1.0, 1.0e+16, -1.5e-7, -0.0]
s: "q\"\\\n\r\t\u0001\u007f\u0085\u2028${x} $${y} é"
b: true
p:
  "a.b ${c}":
    list: []
  "no":
    list: [1, -2]
  or:
    list: []
none: {}
"#;
    assert_eq!(tricky(Format::Yaml), expected);
}

#[test]
fn toml_export() {
    let expected = format!(
        r#"# Generated by sealconf. Edit the config instead of this file.
low = -9223372036854775808
floats = [1.0, 1.0e+16, -1.5e-7, -0.0]
s = "q\"\\\n\r\t\u0001\u007f{}{}${{x}} $${{y}} é"
b = true

[group]
after = 2

[group.inner]
x = 1

[p."a.b ${{c}}"]
list = []

[p.no]
list = [1, -2]

[p.or]
list = []

[none]
"#,
        '\u{85}', '\u{2028}'
    );
    assert_eq!(tricky(Format::Toml), expected);
}

#[test]
fn nix_export() {
    let expected = format!(
        r#"# Generated by sealconf. Edit the config instead of this file.
{{
  group = {{
    inner = {{
      x = 1;
    }};
    after = 2;
  }};
  low = (-9223372036854775807 - 1);
  floats = [ 1.0 1.0e+16 (-1.5e-7) (0.0 * (-1)) ];
  s = "q\"\\\n\r\t{}{}{}{}\${{x}} $\${{y}} é";
  b = true;
  p = {{
    "a.b \${{c}}" = {{
      list = [ ];
    }};
    no = {{
      list = [ 1 (-2) ];
    }};
    "or" = {{
      list = [ ];
    }};
  }};
  none = {{ }};
}}
"#,
        '\u{1}', '\u{7f}', '\u{85}', '\u{2028}'
    );
    assert_eq!(tricky(Format::Nix), expected);
}

#[test]
fn unrepresentable_values_are_errors() {
    let template = "u64 big; string[] s; f64 tiny; obj p.[*] { u8 x = 1; }";
    let config = r#"big = 9223372036854775808; s = ["a\u{0}"]; tiny = 5e-324; p."k\u{0}" {}"#;
    let root = load(template, config).map_err(show).unwrap();
    let big = "`big`: TOML integers cannot be above 9223372036854775807, found 9223372036854775808";
    assert_eq!(export(&root, Format::Toml).unwrap_err(), [big]);
    let nix = export(&root, Format::Nix).unwrap_err();
    assert_eq!(nix.len(), 4, "{nix:?}");
    assert_eq!(nix[0], big.replace("TOML", "Nix"));
    assert_eq!(nix[1], "`s`: Nix strings cannot contain a NUL character");
    assert_eq!(nix[2], "`tiny`: 5e-324 is too close to zero for Nix");
    assert!(nix[3].ends_with("Nix keys cannot contain a NUL character"));
    assert!(export(&root, Format::Json).is_ok() && export(&root, Format::Yaml).is_ok());
}

// Hostile input

/// Not a case in a file, because the readers cannot read such lists yet.
#[test]
fn lists_of_mixed_types() {
    let config = "a = [1, \"x\", true, 0.5, -1]; b.c = a;";
    let expected = "a=[1,\"x\",true,0.5,-1];b{c=[1,\"x\",true,0.5,-1]}";
    assert_eq!(body("any a; any b.[**];", config), Ok(expected.into()));
    assert_eq!(body("any a; any b.[**];", expected), Ok(expected.into()));
}

/// Undeclared fields count towards the limits like any others.
#[test]
fn undeclared_fields_are_limited() {
    let error = |config: &str| show(compile("any [**];", config).unwrap_err());
    let list: Vec<String> = (0..1001).map(|i| format!("k{i}")).collect();
    let list = list.join(",");
    let many = format!("a.[{list}].[{list}] = 1;");
    assert!(error(&many).contains("more than 1000000 fields"));
    let deep = |levels: usize| format!("a{} = 1;", ".a".repeat(levels - 1));
    assert!(compile("any [**];", &deep(MAX_NESTING)).is_ok());
    assert!(error(&deep(MAX_NESTING + 1)).contains("levels deep"));
    // The same inside a list.
    let items = format!("a = [{{ {} }}];", deep(MAX_NESTING - 2));
    assert!(compile("any [**];", &items).is_ok());
    let items = format!("a = [{{ {} }}];", deep(MAX_NESTING - 1));
    assert!(error(&items).contains("levels deep"));
}

#[test]
fn evaluation_is_limited() {
    let error = |template: &str| show(compile(template, "").unwrap_err());

    // Every step doubles the length of a string, or the number of calls.
    let mut strings = "local string s0 = \"0123456789\";".to_string();
    let mut calls = "u64 g0(u64 x) { return x; }".to_string();
    for i in 1..60 {
        let p = i - 1;
        strings += &format!("local string s{i} = s{p} + s{p};");
        calls += &format!("u64 g{i}(u64 x) {{ return g{p}(x) + g{p}(x); }}");
    }
    assert!(error(&strings).contains("too much memory or time"));
    assert!(error(&calls).contains("too much memory or time"));

    // `a0` needs `a1`, which needs `a2`, and so on.
    let (mut locals, mut fields, mut calls) = (String::new(), String::new(), String::new());
    for i in 0..5_000 {
        let next = i + 1;
        locals += &format!("local u8 a{i} = a{next};");
        fields += &format!("u8 a{i} = a{next};");
        calls += &format!("u8 a{i}() {{ u8 v = a{next}(); return v; }}");
    }
    locals += "local u8 a5000 = 1;";
    fields += "u8 a5000 = 1;";
    calls += "u8 a5000() { return 1; }";
    for chain in [locals, fields, calls] {
        assert!(error(&chain).contains("nested steps"));
    }

    // As deep as the parser allows, with several levels of tree per bracket.
    let deep = "-(1+1*".repeat(MAX_NESTING) + "1" + &")".repeat(MAX_NESTING);
    let _ = compile(&format!("f64 a = {deep};"), "");
}

#[test]
fn path_depth_is_limited() {
    let path = |n: usize| vec!["a"; n].join(".");
    let ok = path(MAX_NESTING);
    assert!(compile(&format!("u8 {ok};"), &format!("{ok} = 1;")).is_ok());
    let deep = path(100_000);
    assert!(compile(&format!("u8 {deep};"), "").is_err());
    assert!(compile("", &format!("{deep} = 1;")).is_err());
}

#[test]
fn expansion_is_limited() {
    // Each level doubles the number of fields.
    let body = "obj p.[a, b] {".repeat(40) + &"}".repeat(40);
    let error = show(compile(&body, "").unwrap_err());
    assert!(error.contains("expands to more than"), "{error}");

    let config = format!("p{}.x = 1;", ".[a, b]".repeat(40));
    let error = show(compile("", &config).unwrap_err());
    assert!(error.contains("sets more than"), "{error}");
}

/// Randomly damages the cases. Nothing may panic, output must compile to itself,
/// and a template that passes alone may fail later only because of its values.
#[test]
fn damaged_cases() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as usize
    };
    let (mut parsed, mut compiled) = (0, 0);
    for (path, template, config) in [cases("ok"), cases("err")].concat() {
        for _ in 0..1_000 {
            let mut damage = |src: &str| {
                // Swap whole words, so that many results still parse.
                let mut words: Vec<&str> = src.split_inclusive([' ', '.', '\n']).collect();
                for _ in 0..random(3) {
                    if !words.is_empty() {
                        let (from, to) = (random(words.len()), random(words.len()));
                        words[to] = words[from];
                    }
                }
                words.concat()
            };
            let (template, config) = (damage(&template), damage(&config));
            if let Ok(output) = body(&template, &config) {
                compiled += 1;
                assert_eq!(
                    body(&template, &output).as_ref(),
                    Ok(&output),
                    "{template} {config}"
                );
            }
            let (Ok(template), Ok(_)) = (parse_template(&template), parse_config(&config)) else {
                continue;
            };
            let config = ConfigFiles::single(&config);
            parsed += 1;
            let first = check_template(&template).err();
            let Err(errors) = resolve(&template, &config) else {
                assert_eq!(first, None);
                continue;
            };
            let blamed = errors.into_iter().filter(|e| e.source == Source::Template);
            let blamed: Vec<_> = blamed.map(|e| e.error).collect();
            if let Some(first) = first {
                assert_eq!(blamed, [first]);
                continue;
            }
            // Only the values that a config chooses can break a valid template.
            for error in blamed {
                let causes = [
                    "does not fit",
                    "outside the range",
                    "depends on itself",
                    "division by zero",
                ];
                assert!(
                    causes.iter().any(|cause| error.message.contains(cause)),
                    "{}: {error}",
                    path.display()
                );
            }
        }
    }
    assert!(compiled > 2_000, "only {compiled} damaged cases compiled");
    assert!(parsed > 5_000, "only {parsed} damaged cases parsed");
}
