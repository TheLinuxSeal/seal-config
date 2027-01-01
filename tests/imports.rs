//! Configs that import other files. Most tests use files that exist only in memory.

use sealconf::{ConfigFiles, Diagnostic, Source, load_files, to_compiled};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

const TEMPLATE: &str = "
    string host;
    u8 port = 80;
    obj users.[*] {
        string name = $key;
        string greeting = \"Hi \" + name;
        u8 level;
        string[] groups = [];
    }
    obj[] items { u8 x; u8 y = 1; }
    items = [];
    string shout(string text) { return text + \"!\"; }
";

/// Removes `.` and `..`, as a file system without links would.
fn normal(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            part => result.push(part),
        }
    }
    result
}

/// Reads a config from `files`; the first is the config itself.
fn read(files: &[(&str, &str)]) -> ConfigFiles {
    let others: HashMap<PathBuf, &str> = files
        .iter()
        .map(|(name, text)| (Path::new("/c").join(name), *text))
        .collect();
    let (name, text) = files[0];
    ConfigFiles::read(Path::new("/c").join(name), text, |path| {
        let path = normal(path);
        match others.get(&path) {
            Some(text) => Ok((path, text.as_bytes().to_vec())),
            None => Err("there is no such file".to_string()),
        }
    })
}

fn show(config: &ConfigFiles, error: &Diagnostic) -> String {
    let name = |file: usize| {
        let path = config.files()[file].path.strip_prefix("/c").unwrap();
        path.to_str().unwrap().replace('\\', "/")
    };
    let source = match error.source {
        Source::Template => "template".to_string(),
        Source::Config(file) => name(file),
    };
    let mut text = format!("{source}:{}", error.error);
    for note in &error.notes {
        text += &format!("\n  {}:{}", name(note.file), note.error);
    }
    text
}

/// The body of the compiled file, or all errors.
fn compile_with(template: &str, files: &[(&str, &str)]) -> Result<String, String> {
    let config = read(files);
    match load_files(template, &config) {
        Ok(root) => {
            let text = to_compiled(&root, template, &config);
            Ok(text.split_once('\n').unwrap().1.to_string())
        }
        Err(errors) => {
            let errors: Vec<String> = errors.iter().map(|e| show(&config, e)).collect();
            Err(errors.join("\n"))
        }
    }
}

fn compile(files: &[(&str, &str)]) -> Result<String, String> {
    compile_with(TEMPLATE, files)
}

#[track_caller]
fn same(files: &[(&str, &str)], single: &str) {
    let expected = compile(&[("main", single)]).unwrap();
    assert_eq!(compile(files).unwrap_or_else(|e| panic!("{e}")), expected);
}

#[track_caller]
fn fails(files: &[(&str, &str)], expected: &str) {
    assert_eq!(compile(files).unwrap_err(), expected);
}

#[test]
fn adds_to_the_block_around_it() {
    same(
        &[
            (
                "main",
                "import(\"./net\");
                 users.bob = import(\"./people/bob\");
                 users.kim = { import(\"./people/level\"); name = \"K\"; }
                 users.[sam, tom] = import(\"./people/level\");
                 items = [import(\"./item\"), { x = 2; }, { import(\"./item\"); y = 5; }];",
            ),
            ("net", "host = \"h\"; port = 81;"),
            ("people/bob", "import(\"./level\"); groups = [\"a\"];"),
            ("people/level", "level = 3;"),
            ("item", "x = 7;"),
        ],
        "host = \"h\"; port = 81;
         users.bob = { level = 3; groups = [\"a\"]; }
         users.kim = { level = 3; name = \"K\"; }
         users.[sam, tom].level = 3;
         items = [{ x = 7; }, { x = 2; }, { x = 7; y = 5; }];",
    );
}

#[test]
fn order_does_not_matter() {
    let parts = ["host = \"h\";", "import(\"./a\");", "users.a.level = 1;"];
    for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2]] {
        let main = order.map(|i| parts[i]).concat();
        same(
            &[("main", &main), ("a", "users.a.name = \"A\";")],
            "host = \"h\"; users.a { level = 1; name = \"A\"; }",
        );
    }
}

#[test]
fn an_empty_import_still_adds_its_key() {
    let template = "obj a.[*] { u8 x = 1; }";
    let files = [("main", "a.k = import(\"./e\");"), ("e", "")];
    assert_eq!(compile_with(template, &files).unwrap(), "a{k{x=1}}");
}

#[test]
fn names_belong_to_their_file() {
    // Every file has an `x`, and none sees another's.
    same(
        &[
            (
                "main",
                "local u8 x = 1; local u8 f() { return x; }
                 host = \"h\"; users.a.level = f(); import(\"./b\");",
            ),
            (
                "b",
                "local u8 x = 2; local u8 f() { return x; }
                 users.b { level = f(); } import(\"./c\");",
            ),
            ("c", "local u8 x = 3; users.c.level = x;"),
        ],
        "host = \"h\"; users.a.level = 1; users.b.level = 2; users.c.level = 3;",
    );
    fails(
        &[
            ("main", "local u8 x = 1; host = \"h\"; import(\"./b\");"),
            ("b", "port = x;"),
        ],
        "b:1:8: unknown name `x`; strings need quotes\n  main:1:29: imported here",
    );
}

#[test]
fn shared_functions_and_the_current_key() {
    same(
        &[
            ("main", "host = \"h\"; users.[a, b] = import(\"./u\");"),
            ("u", "level = 1; name = shout($key);"),
        ],
        "host = \"h\"; users.a { level = 1; name = \"a!\"; } users.b { level = 1; name = \"b!\"; }",
    );
}

#[test]
fn fields_are_looked_up_from_the_place_of_the_import() {
    // `level` is the user's own in both the field and the locals; `port` is further out.
    same(
        &[
            (
                "main",
                "host = \"h\"; port = 9; users.a = { level = 1; import(\"./u\"); }
                 users.b = { level = 2; import(\"./u\"); }",
            ),
            (
                "u",
                "local u8 near = level; local u8 far() { return port; }
                 local string own = name;
                 groups = [own, shout(own)]; import(\"./v\");",
            ),
            ("v", "name = host;"),
        ],
        "host = \"h\"; port = 9;
         users.a = { level = 1; name = \"h\"; groups = [\"h\", \"h!\"]; }
         users.b = { level = 2; name = \"h\"; groups = [\"h\", \"h!\"]; }",
    );
    // Inside an item of a list as well.
    same(
        &[
            (
                "main",
                "host = \"h\"; port = 9; items = [{ x = 1; }, import(\"./i\")];",
            ),
            ("i", "local u8 own = x; x = 4; y = own + port;"),
        ],
        "host = \"h\"; port = 9; items = [{ x = 1; }, { x = 4; y = 13; }];",
    );
}

#[test]
fn a_second_import_into_the_same_object_has_no_effect() {
    same(
        &[
            (
                "main",
                "import(\"./a\"); import(\"./b\"); import(\"./x/../common\");
                 users.[u, v] = import(\"./user\"); users.u { import(\"./user\"); }",
            ),
            ("a", "import(\"./common\"); port = 1;"),
            ("b", "import(\"./common\");"),
            ("common", "host = \"h\";"),
            ("user", "level = 1;"),
        ],
        "host = \"h\"; port = 1; users.[u, v].level = 1;",
    );
}

#[test]
fn conflicts_name_both_places() {
    fails(
        &[
            ("main", "host = \"h\";\nport = 1;\nimport(\"./a\");"),
            ("a", "\n  port = 1;"),
        ],
        "a:2:3: `port` is already set in another file
  main:2:1: set here
  main:3:1: imported here",
    );
    // The import comes first here, so the second place is in the config itself.
    fails(
        &[
            ("main", "host = \"h\";\nimport(\"./a\");\nport = 1;"),
            ("a", "port = 1;"),
        ],
        "main:3:1: `port` is already set in another file\n  a:1:1: set here",
    );
    fails(
        &[
            ("main", "host = \"h\"; import(\"./a\"); import(\"./b\");"),
            ("a", "port = 1;"),
            ("b", "port.x = 1;"),
        ],
        "b:1:1: `port` is used as both a value and an object
  a:1:1: first used here
  main:1:28: imported here",
    );
}

#[test]
fn mistakes_name_their_file() {
    fails(
        &[
            ("main", "import(\"./a\");"),
            ("a", "users.x = import(\"./b\");\nhost = 1;"),
            ("b", "level = 300;\ntypo = 1;"),
        ],
        "a:2:8: `host`: expected `string`, found a number
  main:1:1: imported here
b:1:9: `users.x.level`: 300 does not fit in `u8` (0 to 255)
  a:1:11: imported here
  main:1:1: imported here
b:2:1: unknown field `users.x.typo`
  a:1:11: imported here
  main:1:1: imported here",
    );
}

#[test]
fn missing_fields_are_checked_after_merging() {
    fails(
        &[
            ("main", "users.x = import(\"./a\");"),
            ("a", "name = \"n\";"),
        ],
        "main:1:1: missing required field `host`
main:1:7: new key \"x\" in `users` is missing required field `level`",
    );
}

#[test]
fn a_mistake_is_reported_once_for_all_places() {
    fails(
        &[
            ("main", "host = \"h\"; users.[a, b] = import(\"./u\");"),
            ("u", "local u8 bad = 300; level = bad;"),
        ],
        "u:1:16: `bad`: 300 does not fit in `u8` (0 to 255)\n  main:1:28: imported here",
    );
}

#[test]
fn a_broken_place_causes_no_further_mistakes() {
    fails(
        &[
            ("main", "host = \"h\"; typo = import(\"./u\");"),
            ("u", "local u8 x = level; level = x;"),
        ],
        "main:1:13: unknown field `typo`",
    );
}

#[test]
fn values_that_break_the_template_are_traced() {
    let template = "u8 a = 1; u8 b = a * 2;";
    let files = [("main", "\nimport(\"./x\");"), ("x", "a = 200;")];
    assert_eq!(
        compile_with(template, &files).unwrap_err(),
        "template:1:18: `b`: 400 does not fit in `u8` (0 to 255)
  x:1:5: `a` is set to 200 here
  main:2:1: imported here"
    );
}

#[test]
fn files_that_cannot_be_read() {
    fails(
        &[
            (
                "main",
                "import(\"./a\"); import(\"./gone\"); import(\"./b\");",
            ),
            ("a", "x = ;"),
            ("b", "import(\"../gone\");"),
        ],
        "a:1:5: expected a value, found `;`
  main:1:1: imported here
main:1:16: cannot import `./gone`: there is no such file
b:1:1: cannot import `../gone`: there is no such file
  main:1:34: imported here",
    );
}

#[test]
fn circles() {
    let message = "a file cannot import itself, directly or through other files";
    fails(
        &[("main", "x = import(\"./main\");")],
        &format!("main:1:5: {message}"),
    );
    fails(
        &[
            ("main", "import(\"./a\");"),
            ("a", "users.x = import(\"./b\");"),
            ("b", "import(\"./a\");"),
        ],
        &format!("b:1:1: {message}\n  a:1:11: imported here\n  main:1:1: imported here"),
    );
}

/// A chain of files: `line` gives the contents that lead to the next one.
fn chain(length: usize, line: impl Fn(usize) -> String) -> Vec<(String, String)> {
    let mut files: Vec<_> = (0..length)
        .map(|i| (format!("f{i}"), line(i + 1)))
        .collect();
    files.push((format!("f{length}"), "port = 5;".to_string()));
    files
}

fn compile_chain(files: &[(String, String)]) -> Result<String, String> {
    let files: Vec<_> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    compile_with("u8 port = 1; obj a.[*] {}", &files)
}

#[test]
fn limits() {
    let next = |i| format!("import(\"./f{i}\");");
    assert_eq!(compile_chain(&chain(128, next)).unwrap(), "port=5;a{}");
    let error = compile_chain(&chain(129, next)).unwrap_err();
    assert!(
        error.starts_with("f128:1:1: imports lead through more than 128 files"),
        "{error}"
    );

    // A chain that is only too long through a file that was read before.
    let mut files = chain(128, next);
    files[0].1 = "import(\"./f2\"); import(\"./x\");".to_string();
    files.push(("x".to_string(), "import(\"./y\");".to_string()));
    files.push(("y".to_string(), "import(\"./z\");".to_string()));
    files.push(("z".to_string(), "import(\"./f2\");".to_string()));
    assert_eq!(compile_chain(&files).unwrap(), "port=5;a{}");
    files[0].1 = "a.k = import(\"./f2\"); import(\"./x\");".to_string();
    let error = compile_chain(&files).unwrap_err();
    assert!(
        error.contains("imports lead through more than 128 files"),
        "{error}"
    );

    // Each file doubles the work.
    let twice = |i| format!("a = import(\"./f{i}\"); b = import(\"./f{i}\");");
    let error = compile_chain(&chain(60, twice)).unwrap_err();
    assert!(
        error.contains("config sets more than 1000000 fields"),
        "{error}"
    );
}

#[test]
fn header_covers_every_file() {
    let hash = |files: &[(&str, &str)]| {
        let config = read(files);
        let root = load_files(TEMPLATE, &config).unwrap();
        let text = to_compiled(&root, TEMPLATE, &config);
        text.split_once('\n').unwrap().0.to_string()
    };
    let main = ("main", "import(\"./a\"); host = \"h\"; import(\"./a\");");
    let first = hash(&[main, ("a", "port = 1;")]);
    assert_ne!(first, hash(&[main, ("a", "port = 1; ")]));
    assert_eq!(first, hash(&[main, ("a", "port = 1;"), ("unused", "")]));
}

#[test]
fn text_without_a_file_cannot_import() {
    let errors = sealconf::compile("", "import(\"./a\");").unwrap_err();
    assert_eq!(
        errors[0].to_string(),
        "config:1:1: cannot import `./a`: imports are not allowed here"
    );
}

/// The program itself, with real files.
#[test]
fn program() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("imports");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join("main/sub")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
    write("t.slcft", "u8 a; u8 b; u8 c = 0;");
    write("main/m.slcf", "import(\"./sub/é b.slcf\");");
    write("main/sub/é b.slcf", "a = 1; import(\"../../c.slcf\");");
    write("c.slcf", "b = 2;");
    let run = |config: &str| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_sealconf"))
            .current_dir(&folder)
            .args(["build", "t.slcft", config])
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let body = text.split_once('\n').map_or("", |(_, body)| body);
        (
            body.to_string(),
            String::from_utf8(output.stderr).unwrap().replace('\\', "/"),
        )
    };
    assert_eq!(run("main/m.slcf"), ("a=1;b=2;c=0".into(), String::new()));

    write("main/sub/é b.slcf", "a = 300; import(\"../../c.slcf\");");
    write("c.slcf", "b = 300;");
    let errors = run("main/m.slcf").1;
    let main = "  note: main/m.slcf:1:1: imported here\n";
    let problem = "300 does not fit in `u8` (0 to 255)\n";
    assert!(
        errors.starts_with(&format!("main/sub/é b.slcf:1:5: `a`: {problem}{main}")),
        "{errors}"
    );
    // Outside the config's folder, so the whole path is shown.
    assert!(!errors.contains("?"), "{errors}");
    let outside = format!(
        "imports/c.slcf:1:5: `b`: {problem}  note: main/sub/é b.slcf:1:10: imported here\n{main}"
    );
    assert!(errors.ends_with(&outside), "{errors}");

    write("main/m.slcf", "import(\"./sub\");");
    let errors = run("main/m.slcf").1;
    assert_eq!(
        errors,
        "main/m.slcf:1:1: cannot import `./sub`: it is not a file\n"
    );

    write(
        "t.slcft",
        "u8 a; u8 b; u8 c = 0; obj[] d { u8 x; u8 y = 1; } obj e {}",
    );
    write("main/sub/o.slcf", "a = 1; b = 2; import(\"./none.slcf\");");
    write("main/sub/none.slcf", "");
    write("x.slcf", "x = 3;");
    write(
        "main/m.slcf",
        "import(\"./sub/o.slcf\"); d = [{ x = 1; }, import(\"../x.slcf\")];",
    );
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_sealconf"))
        .current_dir(&folder)
        .args(["build", "t.slcft", "main/m.slcf", "--origins", "-f", "yaml"])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text.split_once('\n').unwrap().1,
        "config:
  a: 1
  b: 2
  c: 0
  d:
    - x: 1
      \"y\": 1
    - x: 3
      \"y\": 1
  e: {}
files: [\"m.slcf\", \"sub/o.slcf\", \"sub/none.slcf\", \"../x.slcf\"]
origins:
  a: 1
  b: 1
  d:
    file: 0
    items:
      - x: 0
      - x: 3
  e: {}
"
    );

    #[cfg(unix)]
    {
        // Links lead to the same file, and imports are relative to the real one.
        write("t.slcft", "u8 a; u8 b; u8 c = 0;");
        write("main/sub/é b.slcf", "a = 1; import(\"../../c.slcf\");");
        write("c.slcf", "b = 2;");
        write(
            "main/m.slcf",
            "import(\"./sub/é b.slcf\"); import(\"./link\");",
        );
        std::os::unix::fs::symlink("sub/é b.slcf", folder.join("main/link")).unwrap();
        std::os::unix::fs::symlink("main/m.slcf", folder.join("linked.slcf")).unwrap();
        assert_eq!(run("linked.slcf"), ("a=1;b=2;c=0".into(), String::new()));
    }
}

/// Every case for configs without imports must give the same result when another file
/// imports that config.
#[test]
fn importing_a_whole_config_changes_nothing() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases/check");
    let mut count = 0;
    for kind in ["ok", "err"] {
        for case in std::fs::read_dir(cases.join(kind)).unwrap() {
            let case = case.unwrap().path();
            let read = |name: &str| std::fs::read_to_string(case.join(name)).unwrap();
            let (template, config) = (read("template.slcft"), read("config.slcf"));
            let single = compile_with(&template, &[("file", &config)]);
            let imported = compile_with(
                &template,
                &[("main", "import(\"./file\");"), ("file", &config)],
            );
            // Fields that are missing at the top level belong to the config itself.
            let clean = |text: String| {
                let lines = text
                    .replace("\n  main:1:1: imported here", "")
                    .replace("main:1:1: missing", "file:1:1: missing");
                let mut lines: Vec<String> = lines.lines().map(str::to_string).collect();
                lines.sort();
                lines
            };
            let (single, imported) = (single.map_err(clean), imported.map_err(clean));
            assert_eq!(single, imported, "{}", case.display());
            count += 1;
        }
    }
    assert!(count > 50);
}
