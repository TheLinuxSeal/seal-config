//! Runs the cases that all readers share. See `readers/tests/README.md`.

use sealconf_reader::{Config, Error, FromValue, quote_key, source_hash};
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &str) -> Vec<PathBuf> {
    let entries = fs::read_dir(root().join("readers/tests").join(dir)).unwrap();
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    files.retain(|file| file.extension().is_some_and(|ext| ext == "slcfc"));
    assert!(!files.is_empty());
    files
}

#[test]
fn invalid_files() {
    for file in files("invalid") {
        let text = fs::read_to_string(&file).unwrap();
        let expected = fs::read_to_string(file.with_extension("expected")).unwrap();
        let error = Config::parse(&text).unwrap_err().to_string();
        assert_eq!(
            error,
            expected.strip_suffix('\n').unwrap(),
            "{}",
            file.display()
        );
    }
}

fn quote(text: &str) -> String {
    // A key that is not an identifier is always quoted.
    let quoted = quote_key(&format!(" {text}"));
    format!("\"{}", &quoted[2..])
}

/// Reads a value or a list of values as text.
fn read<'a, T: FromValue<'a>>(
    config: &'a Config,
    path: &str,
    list: bool,
    show: impl Fn(T) -> String,
) -> Result<String, Error> {
    if !list {
        return config.get(path).map(show);
    }
    let items: Vec<String> = config.get::<Vec<T>>(path)?.into_iter().map(show).collect();
    Ok(format!("[{}]", items.join(",")))
}

fn show_keys(object: &Config) -> String {
    let keys: Vec<String> = object.keys().map(quote).collect();
    format!("[{}]", keys.join(","))
}

fn run(config: &Config, ty: &str, path: &str) -> Result<String, Error> {
    let list = ty.ends_with("[]");
    match ty.trim_end_matches("[]") {
        "u8" => read(config, path, list, |v: u8| v.to_string()),
        "u16" => read(config, path, list, |v: u16| v.to_string()),
        "u32" => read(config, path, list, |v: u32| v.to_string()),
        "u64" => read(config, path, list, |v: u64| v.to_string()),
        "i8" => read(config, path, list, |v: i8| v.to_string()),
        "i16" => read(config, path, list, |v: i16| v.to_string()),
        "i32" => read(config, path, list, |v: i32| v.to_string()),
        "i64" => read(config, path, list, |v: i64| v.to_string()),
        "f32" => read(config, path, list, |v: f32| format!("{:08x}", v.to_bits())),
        "f64" => read(config, path, list, |v: f64| format!("{:016x}", v.to_bits())),
        "bool" => read(config, path, list, |v: bool| v.to_string()),
        "string" => read(config, path, list, |v: &str| quote(v)),
        "contains" => Ok(config.contains(path).to_string()),
        "length" => Ok(config.length(path)?.to_string()),
        "object" if list => {
            let keys: Vec<String> = config.objects(path)?.into_iter().map(show_keys).collect();
            Ok(format!("[{}]", keys.join(",")))
        }
        "object" => Ok(show_keys(config.object(path)?)),
        _ => panic!("unknown type {ty}"),
    }
}

#[test]
fn valid_files() {
    for file in files("valid") {
        let config = Config::load(&file).unwrap();
        for line in fs::read_to_string(file.with_extension("get"))
            .unwrap()
            .lines()
        {
            let [ty, path, expected] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!("bad line {line:?}");
            };
            let result = run(&config, ty, path).unwrap_or_else(|e| format!("error: {e}"));
            assert_eq!(result, expected, "{}: {ty} {path}", file.display());
        }
    }
}

/// Writes a config back in the compiled format, which needs every type to be
/// guessed, to check that nothing was lost.
fn rewrite(config: &Config) -> String {
    let mut out = String::new();
    let mut separator = "";
    for key in config.keys() {
        let path = quote_key(key);
        // The compiler also quotes reserved words, but quotes do not matter here.
        out += &format!("{separator}{path}");
        if let Ok(object) = config.object(&path) {
            out += &format!("{{{}}}", rewrite(object));
            separator = "";
            continue;
        }
        if let Ok(objects) = config.objects(&path)
            && !objects.is_empty()
        {
            let items: Vec<String> = objects
                .into_iter()
                .map(|object| format!("{{{}}}", rewrite(object)))
                .collect();
            out += &format!("=[{}]", items.join(","));
            separator = ";";
            continue;
        }
        let number = |v: f64| format!("{v:?}");
        let attempts = [
            run(config, "u64", &path),
            run(config, "i64", &path),
            run(config, "bool", &path),
            run(config, "string", &path),
            read(config, &path, false, number),
            run(config, "u64[]", &path),
            run(config, "i64[]", &path),
            run(config, "bool[]", &path),
            run(config, "string[]", &path),
            read(config, &path, true, number),
        ];
        let value = attempts.into_iter().find_map(Result::ok).unwrap();
        out += &format!("={value}");
        separator = ";";
    }
    out
}

/// Everything the compiler writes must be readable without losing anything.
#[test]
fn compiler_output() {
    let cases = fs::read_dir(root().join("tests/cases/check/ok")).unwrap();
    let mut count = 0;
    for case in cases {
        let case = case.unwrap().path();
        let template = fs::read_to_string(case.join("template.slcft")).unwrap();
        let source = fs::read_to_string(case.join("config.slcf")).unwrap();
        let compiled = sealconf::compile(&template, &source).unwrap();
        let config = Config::parse(&compiled).unwrap();

        let (header, body) = compiled.split_once('\n').unwrap();
        assert!(header.ends_with(source_hash(&compiled).unwrap()));
        assert_eq!(
            rewrite(&config),
            body.replace("\"in\"", "in"),
            "{}",
            case.display()
        );
        count += 1;
    }
    assert!(count > 20);
}

#[test]
fn nested_objects_report_full_paths() {
    let text = format!("//sealconf 1 {}\na{{b{{c=1}}}}", "0".repeat(64));
    let config = Config::parse(&text).unwrap();
    let b = config.object("a").unwrap().object("b").unwrap();
    assert_eq!(b.get::<u8>("c"), Ok(1));
    assert_eq!(
        b.get::<bool>("c").unwrap_err().to_string(),
        "`a.b.c` should be bool, but is a number"
    );
    let error = Config::load("no/such/file.slcfc").unwrap_err().to_string();
    assert!(error.starts_with("no/such/file.slcfc: "), "{error}");
}
