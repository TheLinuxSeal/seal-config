//! Suggestions and descriptions. In these files, `|` marks the cursor.

use sealconf::{
    ConfigFiles, Mount, Outline, Pos, SuggestionKind, declarations, describe, import_paths,
    suggest, suggest_string, unfinished_import,
};

const TEMPLATE: &str = r#"
local string prefix = "Profile ";
local u8 secret(u8 x) { return x; }
string label(string name, u8 n) { return prefix + name; }
u32 memory;
obj profiles.[small, large, *] = {
    string name = (prefix) + $key;
    u8 distance;
    u8 level = 0 in 0..3;
    bool on = true;
}
profiles.large.level = 2;
obj video = { f32 scale = 0.5 in 0.5..2; obj size = { u16 w = 1; u16 h = w * 2; } }
u8 volume.[music, "sound effects"] = 50;
"#;

fn split(marked: &str) -> (String, Pos) {
    let (before, after) = marked.split_once('|').unwrap();
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().unwrap().chars().count() + 1;
    (format!("{before}{after}"), Pos { line, col })
}

fn names(marked: &str, is_template: bool) -> String {
    let (text, pos) = split(marked);
    let outline = Outline::new(TEMPLATE).unwrap();
    let found = suggest(&text, pos, is_template, Some(&outline), &Mount::default());
    let names: Vec<String> = found.into_iter().map(|s| s.text).collect();
    names.join(" ")
}

#[track_caller]
fn config(marked: &str, expected: &str) {
    assert_eq!(names(marked, false), expected, "{marked}");
}

fn hover(marked: &str, is_template: bool) -> Option<String> {
    let (text, pos) = split(marked);
    let outline = Outline::new(TEMPLATE).unwrap();
    let found = describe(&text, pos, is_template, Some(&outline), &Mount::default())?;
    let note = found
        .note
        .map_or(String::new(), |note| format!(" // {note}"));
    Some(found.code + &note)
}

const ROOT: &str = "memory profiles video volume local import";
const PROFILE: &str = "name distance level on";
const BUILT_IN: &str = "upper lower join text length min max";
/// At the start of a statement.
const IN_PROFILE: &str = "name distance level on import";

#[test]
fn suggests_keys() {
    config("|", ROOT);
    config("mem|", ROOT);
    config("memory = 1;\n|\nvideo.scale = 1;", ROOT);
    config("profiles.|", "small large");
    config("profiles.sm|", "small large");
    config("profiles.small.|", PROFILE);
    config("profiles.\"any other\".di|", PROFILE);
    config("profiles.small = { | }", IN_PROFILE);
    config("profiles = { small { level = 1; } large { le|", IN_PROFILE);
    config("profiles.[|", "small large");
    config("profiles.[small, |]", "large");
    config("profiles.[small, large].|", PROFILE);
    config("volume.|", "music \"sound effects\"");
    config("video.size.|", "w h");
    config("video { size { w = 1 } | }", "scale size import");
    config("} |", "");
    // Nothing fits here.
    config("profiles |", "");
    config("video.[|", "");
    config("memory.|", "");
    config("nothing.here.|", "");
    config("// profiles.|", "");
    config("memory = 1; // |", "");
    config("profiles.\"|", "");
}

#[test]
fn suggests_values() {
    let fields = "memory profiles video volume";
    config("memory = |", &format!("label {BUILT_IN} {fields}"));
    config("memory = 1 + mem|", &format!("label {BUILT_IN} {fields}"));
    config("memory = 1 |", "");
    config("memory = 1|", "");
    config("memory = 1.|", "");
    config("memory = \"|", "");
    config("memory = video.|", "scale size");
    config("memory = video.size.|", "w h");
    config(
        "video.size.w = |",
        &format!("label {BUILT_IN} w h scale size {fields}"),
    );
    config("video.size.w = size.|", "w h");
    config(
        "local u8 mine = 1; profiles.small.on = |; local u8 f(u8 x) { return x; }",
        &format!("true false mine f label {BUILT_IN} {PROFILE} {fields} $key"),
    );
    config(
        "local u8 f(u8 x, string[] y) { u8 z = x; return |",
        &format!("true false x y z f label {BUILT_IN} {fields}"),
    );
    config("local u8 f(u8 x) { |", &format!("return {TYPES}"));
    config("local |", TYPES);
    config("local u8 |", "");
    config(
        "memory = label(\"a\", |)",
        &format!("label {BUILT_IN} {fields}"),
    );
}

const TYPES: &str = "u8 u16 u32 u64 i8 i16 i32 i64 f32 f64 bool string";

#[test]
fn suggests_in_templates() {
    let fields = "memory profiles video volume";
    assert_eq!(names("|", true), format!("{fields} local obj {TYPES} any"));
    assert_eq!(names("u8 |", true), "");
    assert_eq!(names("u8 video.|", true), "scale size");
    assert_eq!(names("profiles.[*].|", true), PROFILE);
    assert_eq!(names("memory = 1 in |", true), "");
    assert_eq!(names("memory = 1 in 0..|", true), "");
    assert_eq!(
        names("local u8 a = 1; u8 f(u8 b) { return b; } memory = |", true),
        format!("a f label {BUILT_IN} {fields}")
    );
}

#[test]
fn describes_names() {
    let config = |marked| hover(marked, false);
    let some = |text: &str| Some(text.to_string());
    assert_eq!(
        config("mem|ory = 1;"),
        some("u32 memory // Required: it has no default.")
    );
    assert_eq!(config("|video.scale = 1;"), some("obj video"));
    assert_eq!(
        config("video.scale| = 1;"),
        some("f32 video.scale = 0.5 in 0.5..2.0")
    );
    assert_eq!(
        config("pro|files.small {}"),
        some("obj profiles.[small, large, *]")
    );
    assert_eq!(
        config("profiles { \"my own\" { na|me = \"\"; } }"),
        some("string profiles.\"my own\".name = (prefix) + $key")
    );
    assert_eq!(
        config("profiles.large.lev|el = 1;"),
        some("u8 profiles.large.level = 2 in 0..3")
    );
    assert_eq!(
        config("profiles.[small, large].lev|el = 1;"),
        some("u8 profiles.[small, large].level // The default depends on the key.")
    );
    assert_eq!(
        config("volume.\"sound eff|ects\" = 1;"),
        some("u8 volume.\"sound effects\" = 50")
    );
    assert_eq!(
        config("memory = video.size.|h;"),
        some("u16 video.size.h = w * 2")
    );
    assert_eq!(
        config("video.size.w = sc|ale;"),
        some("f32 scale = 0.5 in 0.5..2.0")
    );
    assert_eq!(
        config("memory = la|bel(\"a\", 1);"),
        some("string label(string name, u8 n)")
    );
    assert_eq!(
        config("memory = my|ne; local u8 myne = (1 + 2) * 3;"),
        some("local u8 myne = (1 + 2) * 3")
    );
    assert_eq!(
        config("local u8 f(u8 abc) { return a|bc; }"),
        some("u8 abc")
    );
    // Later mistakes do not matter.
    assert_eq!(config("vid|eo = 1; \"unclosed"), some("obj video"));

    for nothing in [
        "memory |= 1;",
        "memory = \"video|\";",
        "unknown| = 1;",
        "memory = secret|(1);",
        "memory = pre|fix;",
        "memory = tr|ue;",
        "loc|al u8 a = 1;",
        "// mem|ory",
        "|",
    ] {
        assert_eq!(config(nothing), None, "{nothing}");
    }
    assert_eq!(
        hover("u8 profiles.[*].lev|el = 0;", true),
        some("u8 profiles.[*].level // The default depends on the key.")
    );
    assert_eq!(
        hover("u8 ar|ea(u8 w) { return w; }", true),
        some("u8 area(u8 w)")
    );
}

const COMMENTED: &str = "\
// Not about memory.

// How much memory to use,
//   in megabytes.
u32 memory;
// The video settings.
u8 video.fps = 60;
/// Adds things.
u8 add(u8 a) { return a; }
obj profiles.[
    // For old machines.
    small,
    large,
    *
] = { u8 level = 0; }
profiles.small.level = 1;
";

#[test]
fn shows_comments() {
    let outline = Outline::new(COMMENTED).unwrap();
    let comment = |marked: &str| {
        let (text, pos) = split(marked);
        describe(&text, pos, false, Some(&outline), &Mount::default())
            .unwrap()
            .comment
    };
    let some = |text: &str| Some(text.to_string());
    assert_eq!(
        comment("mem|ory"),
        some("How much memory to use,\nin megabytes.")
    );
    assert_eq!(comment("video.f|ps"), some("The video settings."));
    // That comment is not about the whole object.
    assert_eq!(comment("vid|eo.fps"), None);
    assert_eq!(comment("memory = a|dd(1)"), some("Adds things."));
    assert_eq!(comment("profiles.sm|all"), some("For old machines."));
    assert_eq!(comment("profiles.lar|ge"), None);
    assert_eq!(
        comment("// Mine.\nlocal u8 x = 1; memory = |x;"),
        some("Mine.")
    );
    let found = suggest("", Pos::START, false, Some(&outline), &Mount::default());
    assert_eq!(found[0].comment, comment("mem|ory"));
}

#[test]
fn shows_block_comments() {
    let comment = |before: &str| {
        let text = format!("{before}local u8 x = 1; u8 y = x;");
        let outline = Outline::new(&text).unwrap();
        let (line, last) = (text.lines().count(), text.lines().last().unwrap());
        let col = last.chars().count() - 1;
        let found = describe(
            &text,
            Pos { line, col },
            true,
            Some(&outline),
            &Mount::default(),
        );
        found.unwrap().comment.unwrap_or_default()
    };
    for (before, expected) in [
        ("/* One. */\n", "One."),
        ("/* One. */ ", "One."),
        ("/* One.\n   Two. */\n", "One.\nTwo."),
        ("/**\r\n * One.\r\n *\r\n * Two.\r\n */\r\n", "One.\n\nTwo."),
        ("/* Any of:\n * a\nb */\n", "Any of:\n* a\nb"),
        ("/* One. */\n\n", ""),
        ("/**/\n", ""),
        ("/***/\n", ""),
        // Only the nearest one, or all lines of the other kind.
        ("/* One. */\n/* Two. */\n", "Two."),
        ("// One.\n/* Two. */\n", "Two."),
        ("/* One. */\n// Two.\n// Three.\n", "Two.\nThree."),
        // About the statement before.
        ("local u8 a = 1; /* One. */\n", ""),
        ("local u8 a = 1; // One.\n// Two.\n", "Two."),
        ("local u8 a = 1;\n/* /* \" // */\n", "/* \" //"),
    ] {
        assert_eq!(comment(before), expected, "{before:?}");
    }
    // The same for fields.
    let text = "/* A. */ obj a { /* B. */ u8 b; u8 c; /* D. */ u8 d; }";
    let outline = Outline::new(text).unwrap();
    let comment = |name: &str| {
        let text = format!("a.{name} = 1;");
        let pos = Pos { line: 1, col: 3 };
        let found = describe(&text, pos, false, Some(&outline), &Mount::default());
        found.unwrap().comment
    };
    assert_eq!(comment("b").as_deref(), Some("B."));
    assert_eq!(comment("c"), None);
    assert_eq!(comment("d").as_deref(), Some("D."));

    // Nothing is suggested inside one, and an open one hides nothing before it.
    let names = |text: &str| {
        let (text, pos) = split(text);
        suggest(&text, pos, true, None, &Mount::default()).len()
    };
    assert_eq!(names("u8 a; /* | */"), 0);
    assert_eq!(names("u8 a; /* |"), 0);
    assert!(names("u8 a; /* */ |") > 0);
    assert!(names("| /* open") > 0);
}

#[test]
fn finds_declarations() {
    let outline = Outline::new(COMMENTED).unwrap();
    let find = |marked: &str, is_template| {
        let (text, pos) = split(marked);
        let found = declarations(&text, pos, is_template, Some(&outline), &Mount::default());
        let show = |place: &sealconf::Declaration| {
            let file = if place.in_template {
                "template"
            } else {
                "here"
            };
            format!("{file} {}", place.pos)
        };
        found.iter().map(show).collect::<Vec<_>>().join(", ")
    };
    assert_eq!(find("mem|ory = 1;", false), "template 5:5");
    assert_eq!(find("video.fp|s = 1;", false), "template 7:10");
    assert_eq!(find("vide|o.fps = 1;", false), "template 7:4");
    assert_eq!(find("memory = ad|d(1);", false), "template 9:4");
    assert_eq!(find("pro|files.small {}", false), "template 10:5");
    assert_eq!(find("profiles.lar|ge {}", false), "template 13:5");
    assert_eq!(find("profiles.mi|ne {}", false), "template 10:14");
    // The declaration, not the later default.
    assert_eq!(find("profiles.small.lev|el = 1;", false), "template 15:10");
    assert_eq!(
        find("profiles.[small, large].lev|el = 1;", false),
        "template 15:10"
    );
    assert_eq!(find("local u8 x = 1; memory = x|;", false), "here 1:10");
    assert_eq!(
        find("local u8 f(u8 x) { u8 y = x; return |y; }", false),
        "here 1:23"
    );
    assert_eq!(find("local u8 f(u8 x) { return |x; }", false), "here 1:15");
    assert_eq!(find("unknown| = 1;", false), "");
    assert_eq!(
        find("u8 f() { return 1; } memory = f|();", true),
        "template 1:4"
    );
}

#[test]
fn knows_optional_fields() {
    let outline = Outline::new("string[]? tags; u8? level in 0..3; u8 id;").unwrap();
    let found = suggest("", Pos::START, false, Some(&outline), &Mount::default());
    let details: Vec<&str> = found.iter().map(|s| s.detail.as_str()).collect();
    let fields = ["string[]?", "u8? in 0..3", "u8 (required)"];
    assert_eq!(details[..3], fields);
    let found = describe(
        "level",
        Pos::START,
        false,
        Some(&outline),
        &Mount::default(),
    )
    .unwrap();
    assert_eq!(found.code, "u8? level in 0..3");
    assert_eq!(found.note, Some("Optional: left out if it is not set."));
    // The mark does not hide the path after it.
    assert_eq!(names("string[]? video.|", true), "scale size");
}

const CHOICES: &str = "
    string quality = \"medium\" in [\"low\", \"medium\", \"very high\"];
    u32 rate in [44100, 48000];
    string[] outputs each in [\"screen\", \"fi\\\"le\"];
    string free;
    obj[]? items { string kind in [\"a\", \"b\"]; }
";

#[test]
fn suggests_allowed_values() {
    let outline = Outline::new(CHOICES).unwrap();
    let values = |marked: &str, is_template: bool| {
        let (text, pos) = split(marked);
        let found = suggest(&text, pos, is_template, Some(&outline), &Mount::default());
        let found = found
            .into_iter()
            .filter(|s| s.kind == SuggestionKind::Value);
        let found: Vec<String> = found.map(|s| s.text + &s.detail).collect();
        found.join(" ")
    };
    let all = r#""low" "medium"default "very high""#;
    assert_eq!(values("quality = |", false), all);
    assert_eq!(values("quality = |;", true), all);
    assert_eq!(values("rate = |", false), "44100 48000");
    assert_eq!(values("outputs = [|", false), r#""screen" "fi\"le""#);
    assert_eq!(
        values("outputs = [lower(\"A\"), |]", false),
        r#""screen" "fi\"le""#
    );
    assert_eq!(values("items = [{ kind = |", false), r#""a" "b""#);
    for nothing in [
        "quality = \"lo\" + |",
        "quality = lower(|",
        "quality = [|",
        "outputs = |",
        "outputs = [\"a\" + |",
        "outputs = [join([\"a\", |",
        "free = |",
    ] {
        assert_eq!(values(nothing, false), "", "{nothing}");
    }

    let inside = |marked: &str| {
        let (text, pos) = split(marked);
        let (typed, found) = suggest_string(&text, pos, &outline, &Mount::default())?;
        let found: Vec<String> = found.into_iter().map(|s| s.text).collect();
        Some(format!("{typed}: {}", found.join(", ")))
    };
    let some = |text: &str| Some(text.to_string());
    assert_eq!(inside("quality = \"|\";"), some(": low, medium, very high"));
    assert_eq!(
        inside("quality = \"very h|"),
        some("very h: low, medium, very high")
    );
    assert_eq!(
        inside("outputs = [\"screen\", \"f|\"];"),
        some("f: screen, fi\\\"le")
    );
    assert_eq!(inside("items = [{ kind = \"|\"; }];"), some(": a, b"));
    for nothing in [
        "free = \"|",
        "// quality = \"|",
        "// \"\nquality = |",
        "quality = \"low\"|",
        "quality = \"a\" + \"|",
        "outputs = \"|",
        "\"|",
        "rate = \"|",
    ] {
        assert_eq!(inside(nothing), None, "{nothing}");
    }
}

#[test]
fn describes_allowed_values() {
    let long: Vec<String> = (0..100).map(|n| n.to_string()).collect();
    let template = format!("{CHOICES} u8 long in [{}];", long.join(", "));
    let outline = Outline::new(&template).unwrap();
    let code = |name: &str| {
        let found = describe(name, Pos::START, false, Some(&outline), &Mount::default());
        found.unwrap().code
    };
    assert_eq!(
        code("quality"),
        r#"string quality = "medium" in ["low", "medium", "very high"]"#
    );
    assert_eq!(
        code("outputs"),
        r#"string[] outputs each in ["screen", "fi\"le"]"#
    );
    assert!(code("long").ends_with(", 28, 29 and 70 more]"));
}

#[test]
fn knows_lists_of_objects() {
    let template = "
        u8 base;
        // Where to listen.
        obj[] addresses {
            // An IP address.
            string address;
            u8? prefix;
            obj[]? inner { u8 x; }
        }
        addresses = [{ address = \"a\"; }];
        obj[]? routes.[*] { u16 port; }
    ";
    let outline = Outline::new(template).unwrap();
    let names = |text: &str, is_template| {
        let (text, pos) = split(text);
        let found = suggest(&text, pos, is_template, Some(&outline), &Mount::default());
        let names: Vec<String> = found.into_iter().map(|s| s.name).collect();
        names.join(" ")
    };
    let fields = "address prefix inner";
    for text in [
        "addresses = [{ |",
        "addresses = [{ | }];",
        "addresses = [{ address = \"x\"; }, { |",
        "addresses = [{ inner = [{ x = 1; }]; |",
        "addresses = [{ inner = [{ x = 1; }, {}] }, {}, { | }]",
    ] {
        assert_eq!(names(text, false), format!("{fields} import"), "{text}");
    }
    assert_eq!(names("addresses = [{ inner = [{ |", false), "x import");
    assert_eq!(names("routes.a = [{ |", false), "port import");
    assert_eq!(names("routes = { a = [{ |", false), "port import");
    // After a list, the fields around it come next.
    let outside = "base addresses routes local import";
    assert_eq!(names("addresses = [{ inner = [{}]; }]; |", false), outside);
    assert_eq!(names("routes { a = [{}] } |", false), outside);
    // Only `[{ ... }]` fits here, or an import instead of a block.
    assert_eq!(names("addresses = |", false), "");
    assert_eq!(names("addresses = [|", false), "import");
    assert_eq!(names("addresses = [{}, |", false), "import");
    assert_eq!(names("addresses = [{} |", false), "");
    assert_eq!(names("addresses = [import(\"./a\"), |", false), "import");
    assert_eq!(
        names("addresses = [import(\"./a\"), { |", false),
        format!("{fields} import")
    );
    assert_eq!(names("addresses = [|", true), "");
    // Values can use the fields around the list.
    assert!(names("addresses = [{ prefix = |", false).contains("address prefix inner base"));
    // In the template, the block describes the items.
    assert!(names("obj[] addresses { |", true).starts_with(fields));

    let hover = |text: &str| {
        let (text, pos) = split(text);
        let found = describe(&text, pos, false, Some(&outline), &Mount::default()).unwrap();
        (found.code, found.note.unwrap_or(""), found.comment)
    };
    let comment = |text: &str| Some(text.to_string());
    assert_eq!(
        hover("addr|esses = [];"),
        (
            "obj[] addresses = [...]".into(),
            "",
            comment("Where to listen.")
        )
    );
    assert_eq!(
        hover("addresses = [{}, { addr|ess"),
        (
            "string address".into(),
            "Required: it has no default.",
            comment("An IP address.")
        )
    );
    assert_eq!(hover("routes.a|").0, "obj[]? routes.a");
}

const OPEN: &str = "
    // Passed on to the program.
    obj settings { u8 level = 1; any [**]; }
    obj labels { string [*]; }
    obj profiles.[*] { any? extra; obj inner { u8 x = 1; } any [**]; }
    obj[] items { u8 id; bool [*]; }
    any value;
    obj closed { u8 x = 1; }
";

#[test]
fn suggests_with_undeclared_fields() {
    let outline = Outline::new(OPEN).unwrap();
    let names = |text: &str, is_template| {
        let (text, pos) = split(text);
        let found = suggest(&text, pos, is_template, Some(&outline), &Mount::default());
        let names: Vec<String> = found.into_iter().map(|s| s.name).collect();
        names.join(" ")
    };
    assert_eq!(names("settings.|", false), "level");
    assert_eq!(names("settings = { a.b = 1; |", false), "level import");
    assert_eq!(names("settings.a.|", false), "");
    assert_eq!(names("profiles.a.|", false), "extra inner");
    for any in ["value = |", "settings.a = |", "settings.a.b = |"] {
        assert!(names(any, false).starts_with("true false "), "{any}");
    }
    assert!(names("items = [{ a = |", false).starts_with("true false "));
    assert!(!names("labels.a = |", false).contains("true"));
    // A template cannot calculate with `any`, and a config can.
    assert!(names("local u8 a = |", false).contains(" value"));
    assert!(!names("local u8 a = |", true).contains(" value"));
    // `any` is a type here, and a name there.
    assert_eq!(names("any |", true), "");
    assert_eq!(names("any settings.|", true), "level");
    assert_eq!(names("any? settings.|", true), "level");
    assert_eq!(names("any [**]; settings.|", true), "level");
    assert_eq!(
        names("obj settings { any [**]; |", true),
        names("obj settings { |", true)
    );
    assert_eq!(names("u8 any = 1; settings.|", true), "level");
}

#[test]
fn describes_undeclared_fields() {
    let outline = Outline::new(OPEN).unwrap();
    let hover = |text: &str, is_template| {
        let (text, pos) = split(text);
        let found = describe(&text, pos, is_template, Some(&outline), &Mount::default());
        found.map(|found| (found.code, found.note))
    };
    let undeclared = |text: &str, code: &str| {
        let note = "The template does not declare this name.";
        assert_eq!(
            hover(text, false),
            Some((code.into(), Some(note))),
            "{text}"
        );
    };
    undeclared("settings.fo|o = 1;", "any settings.[**]");
    undeclared("settings = { a { b.fo|o = 1; } }", "any settings.[**]");
    undeclared("profiles.a.ip|v4.method = 1;", "any profiles.a.[**]");
    undeclared("labels.fo|o = \"x\";", "string labels.[*]");
    undeclared("items = [{ fo|o = true; }];", "bool [*]");
    assert_eq!(
        hover("sett|ings.foo = 1;", false),
        Some(("obj settings".into(), Some("Accepts other fields too.")))
    );
    // Declared fields stay as they are.
    assert_eq!(
        hover("settings.lev|el = 1;", false),
        Some(("u8 settings.level = 1".into(), None))
    );
    // These are mistakes.
    for wrong in [
        "clo|sed.y = 1;",
        "closed.fo|o = 1;",
        "labels.a.fo|o = 1;",
        "profiles.a.inner.fo|o = 1;",
        "settings.level.fo|o = 1;",
        "settings.[a, b].fo|o = 1;",
        "fo|o = 1;",
    ] {
        let found = hover(wrong, false);
        assert!(found.is_none_or(|(_, note)| note.is_none()), "{wrong}");
    }
    assert_eq!(hover("settings.fo|o = 1;", true), None);

    let (text, pos) = split("settings.a.fo|o = 1;");
    let found = declarations(&text, pos, false, Some(&outline), &Mount::default());
    let line: Vec<(bool, usize)> = found.iter().map(|d| (d.in_template, d.pos.line)).collect();
    assert_eq!(line, [(true, 3)]);
}

/// Editors ask at any point of any file, so nothing may panic.
#[test]
fn survives_every_position() {
    let config = "profiles.[small, \"é😀\"] = { name = label(\"\\n\", 1) + $key; }\r\n\
                  local u8[] f(u8 x, u8[] y) { u8 z = [1, x]; return z.a.b; } } { ( [ a.. in 1..2 \"";
    let outline = Outline::new(TEMPLATE).unwrap();
    let open = Outline::new(OPEN).unwrap();
    let choices = Outline::new(CHOICES).unwrap();
    for text in [TEMPLATE, config, OPEN, CHOICES] {
        for start in text.char_indices().map(|(index, _)| index).step_by(3) {
            let text = &text[start..];
            for (line, content) in text.split('\n').enumerate().take(2) {
                for col in 1..=content.chars().count() + 2 {
                    let pos = Pos {
                        line: line + 1,
                        col,
                    };
                    for outline in [&outline, &choices] {
                        suggest_string(text, pos, outline, &Mount::default());
                    }
                    for is_template in [false, true] {
                        for outline in [None, Some(&outline), Some(&open)] {
                            suggest(text, pos, is_template, outline, &Mount::default());
                            describe(text, pos, is_template, outline, &Mount::default());
                            declarations(text, pos, is_template, outline, &Mount::default());
                        }
                    }
                }
            }
        }
    }
}

/// Where a config puts the one file that it imports.
fn mount(main: &str) -> Mount {
    let files = ConfigFiles::read("main".into(), main, |path| {
        Ok((path.to_path_buf(), Vec::new()))
    });
    files.mount(1).unwrap()
}

#[test]
fn starts_from_the_place_of_the_import() {
    let outline = Outline::new(TEMPLATE).unwrap();
    let names = |main: &str, text: &str| {
        let (text, pos) = split(text);
        let found = suggest(&text, pos, false, Some(&outline), &mount(main));
        let names: Vec<String> = found.into_iter().map(|s| s.text).collect();
        names.join(" ")
    };
    let here = "import(\"./a\");";
    let small = "profiles.small = import(\"./a\");";
    assert_eq!(names(here, "|"), ROOT);
    let start = "name distance level on local import";
    for main in [
        small,
        "profiles.[small, large] { level = 1; import(\"./a\"); }",
        "memory = 1; profiles.other { import(\"./a\"); }",
    ] {
        assert_eq!(names(main, "|"), start, "{main}");
        assert_eq!(names(main, "level = 1; na|"), start, "{main}");
    }
    assert_eq!(names("video { import(\"./a\") }", "size { |"), "w h import");
    assert_eq!(names("profiles = import(\"./a\");", "small.|"), PROFILE);

    // Values can use the fields around the import, and locals start there too.
    let fields = "name distance level on memory profiles video volume";
    assert_eq!(
        names(small, "local u8 x = 1; on = |"),
        format!("true false x label {BUILT_IN} {fields} $key")
    );
    assert_eq!(
        names(small, "local u8 x = |"),
        format!("true false x label {BUILT_IN} {fields}")
    );
    assert_eq!(names(small, "level = video.size.|"), "w h");

    let (text, pos) = split("dist|ance = 1;");
    let found = describe(&text, pos, false, Some(&outline), &mount(small)).unwrap();
    assert_eq!(found.code, "u8 profiles.small.distance");
    let found = declarations(&text, pos, false, Some(&outline), &mount(small));
    assert_eq!(found[0].pos, Pos { line: 8, col: 8 });
}

#[test]
fn finds_mounts() {
    // Through other files, which are all read before.
    let files = ConfigFiles::read(
        "main".into(),
        "a = 1; import(\"./none\"); video = import(\"./middle\");",
        |path| {
            let text = match path.file_name().unwrap().to_str().unwrap() {
                "middle" => "import(\"./none\"); size { import(\"./last\"); }",
                _ => "",
            };
            let path = path.file_name().unwrap().into();
            Ok((path, text.into()))
        },
    );
    let index = |name: &str| {
        let mut files = files.files().iter();
        files
            .position(|file| file.path.to_str() == Some(name))
            .unwrap()
    };
    let outline = Outline::new(TEMPLATE).unwrap();
    for (file, expected) in [
        ("main", "memory"),
        ("none", "memory"),
        ("middle", "scale"),
        ("last", "w"),
    ] {
        let mount = files.mount(index(file)).unwrap();
        let found = suggest("", Pos::START, false, Some(&outline), &mount);
        assert_eq!(found[0].name, expected);
    }
}

#[test]
fn describes_import() {
    let text = "import(\"./a\"); import = import;";
    let describe = |col| {
        let pos = Pos { line: 1, col };
        describe(text, pos, false, None, &Mount::default())
    };
    assert_eq!(describe(3).unwrap().code, "import(\"./other.slcf\")");
    assert_eq!(describe(17), None);
    assert_eq!(describe(26), None);
}

#[test]
fn finds_paths_in_imports() {
    let found =
        import_paths("import(\"./é\"); a = [import ( \"b\" + ]; x = \"import(\"; $ import(\"c\")");
    let found: Vec<_> = found
        .iter()
        .map(|i| (i.path.as_str(), i.start.col, i.end.col))
        .collect();
    assert_eq!(found, [("./é", 8, 13), ("b", 30, 33)]);

    for (marked, expected) in [
        ("import(\"|", Some("")),
        ("a = [import(\"./b/c|\")];", Some("./b/c")),
        ("import(\"./a\"|)", None),
        ("import(\"./a\"); x = \"b|\"", None),
        ("// import(\"./a|", None),
        ("import(|", None),
    ] {
        let (text, pos) = split(marked);
        assert_eq!(unfinished_import(&text, pos), expected, "{marked}");
    }
}
