//! Talks to `sealconf lsp` the way an editor does.

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Editor {
    server: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    folder: PathBuf,
}

impl Editor {
    /// Starts a server for a new folder with some files in it.
    fn start(name: &str, files: &[(&str, &str)], params: Value) -> Editor {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("lsp é {name}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        for (file, text) in files {
            let file = folder.join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let mut server = Command::new(env!("CARGO_BIN_EXE_sealconf"))
            .arg("lsp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut editor = Editor {
            input: server.stdin.take().unwrap(),
            output: BufReader::new(server.stdout.take().unwrap()),
            server,
            folder,
        };
        let mut all = json!({ "rootUri": editor.uri(""), "capabilities": {} });
        for (key, value) in params.as_object().unwrap() {
            all[key] = value.clone();
        }
        let answer = editor.request("initialize", all);
        assert_eq!(
            answer["result"]["capabilities"]["textDocumentSync"]["change"],
            1
        );
        editor.notify("initialized", json!({}));
        editor
    }

    fn uri(&self, file: &str) -> String {
        let path = self.folder.join(file).to_str().unwrap().replace('\\', "/");
        // VS Code also escapes the colon after a drive letter.
        let path = path
            .replace(' ', "%20")
            .replace('é', "%C3%A9")
            .replace(':', "%3A");
        format!("file:///{}", path.trim_start_matches('/'))
    }

    fn send_raw(&mut self, body: &str) {
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send_raw(&json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string());
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let message = json!({ "jsonrpc": "2.0", "id": method, "method": method, "params": params });
        self.send_raw(&message.to_string());
        let answer = self.receive();
        assert_eq!(answer["id"], method, "{answer}");
        answer
    }

    fn receive(&mut self) -> Value {
        let mut header = String::new();
        self.output.read_line(&mut header).unwrap();
        let length = header.trim().strip_prefix("Content-Length: ").unwrap();
        let mut body = vec![0; length.parse().unwrap()];
        self.output.read_exact(&mut [0; 2]).unwrap();
        self.output.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// Waits for the mistakes in a file, as `line:first-last message`, from 0.
    fn mistakes(&mut self, file: &str) -> Vec<String> {
        let params = self.published(file);
        let show = |d: &Value| {
            let (start, end) = (&d["range"]["start"], &d["range"]["end"]);
            assert_eq!(start["line"], end["line"]);
            let (first, last) = (&start["character"], &end["character"]);
            let message = d["message"].as_str().unwrap();
            format!("{}:{first}-{last} {message}", start["line"])
        };
        params["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(show)
            .collect()
    }

    fn published(&mut self, file: &str) -> Value {
        let message = self.receive();
        assert_eq!(message["method"], "textDocument/publishDiagnostics");
        assert_eq!(message["params"]["uri"], self.uri(file));
        message["params"].clone()
    }

    fn open(&mut self, file: &str, text: &str) {
        let uri = self.uri(file);
        let document = json!({ "uri": uri, "languageId": "sealconf", "version": 1, "text": text });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
    }

    fn change(&mut self, file: &str, text: &str) {
        let document = json!({ "uri": self.uri(file), "version": 2 });
        let params = json!({ "textDocument": document, "contentChanges": [{ "text": text }] });
        self.notify("textDocument/didChange", params);
    }

    fn close(&mut self, file: &str) {
        let document = json!({ "uri": self.uri(file) });
        self.notify("textDocument/didClose", json!({ "textDocument": document }));
    }

    fn stop(mut self) {
        assert_eq!(self.request("shutdown", Value::Null)["result"], Value::Null);
        self.notify("exit", Value::Null);
        assert!(self.server.wait().unwrap().success());
    }
}

#[test]
fn checks_while_typing() {
    let files = [("game.slcft", "u8 a; string b = \"\";")];
    let mut editor = Editor::start("typing", &files, json!({}));
    editor.open("game.slcf", "a = 300;\nbad = 1;");
    assert_eq!(
        editor.mistakes("game.slcf"),
        [
            "0:4-7 `a`: 300 does not fit in `u8` (0 to 255)",
            "1:0-3 unknown field `bad`"
        ]
    );
    editor.change("game.slcf", "a = 3;");
    assert_eq!(editor.mistakes("game.slcf"), [""; 0]);

    // Columns count UTF-16 units, so the emoji takes two.
    editor.change("game.slcf", "a = 3; b = \"😀é\" + \"\\\"x\" + 5;\r\n");
    let found = editor.mistakes("game.slcf");
    assert_eq!(found.len(), 1);
    assert!(found[0].starts_with("0:"), "{found:?}");
    editor.change("game.slcf", "/*");
    assert!(editor.mistakes("game.slcf")[0].starts_with("0:0-1 "));
    editor.change("game.slcf", "a = 3; b = \"😀\"; c = 1;");
    assert!(editor.mistakes("game.slcf")[0].starts_with("0:17-18 "));

    editor.close("game.slcf");
    assert_eq!(editor.mistakes("game.slcf"), [""; 0]);
    editor.stop();
}

#[test]
fn uses_the_open_template() {
    let mut editor = Editor::start("template", &[("game.slcft", "u8 a;")], json!({}));
    editor.open("game.slcf", "a = 300;");
    assert_eq!(editor.mistakes("game.slcf").len(), 1);

    // An unsaved change to the template also rechecks the config.
    editor.open("game.slcft", "u16 a;");
    assert_eq!(editor.mistakes("game.slcf"), [""; 0]);
    assert_eq!(editor.mistakes("game.slcft"), [""; 0]);
    editor.change("game.slcft", "u16 a; u8 a;");
    let config = editor.mistakes("game.slcf");
    let template = editor.mistakes("game.slcft");
    assert_eq!(template.len(), 1);
    assert!(template[0].starts_with("0:"), "{template:?}");
    assert!(config[0].contains(" game.slcft:1:"), "{config:?}");

    // Closing it without saving goes back to the saved file.
    editor.close("game.slcft");
    assert_eq!(editor.mistakes("game.slcft"), [""; 0]);
    assert_eq!(editor.mistakes("game.slcf").len(), 1);
    fs::write(editor.folder.join("game.slcft"), "u32 a;").unwrap();
    editor.notify("workspace/didChangeWatchedFiles", json!({ "changes": [] }));
    assert_eq!(editor.mistakes("game.slcf"), [""; 0]);
    editor.stop();
}

#[test]
fn finds_the_template() {
    let files = [("shared.slcft", "u8 a;"), ("own.slcft", "bool a;")];
    let options = json!({ "initializationOptions": { "template": "shared.slcft" } });
    let mut editor = Editor::start("find", &files, options);
    editor.open("own.slcf", "a = true;");
    assert_eq!(editor.mistakes("own.slcf"), [""; 0]);
    editor.open("other.slcf", "a = 1;");
    assert_eq!(editor.mistakes("other.slcf"), [""; 0]);
    editor.close("own.slcf");
    editor.mistakes("own.slcf");

    let mut configure = |template: &str| {
        let settings = json!({ "sealconf": { "template": template } });
        editor.notify(
            "workspace/didChangeConfiguration",
            json!({ "settings": settings }),
        );
        editor.published("other.slcf")["diagnostics"][0].clone()
    };
    let missing = configure("missing.slcft");
    assert_eq!(missing["severity"], 1);
    let message = missing["message"].as_str().unwrap();
    assert!(
        message.starts_with("cannot read the template `missing.slcft`: "),
        "{message}"
    );
    let none = configure("");
    assert_eq!(none["severity"], 3);
    assert_eq!(
        none["message"],
        "only the syntax was checked, because `other.slcft` was not found next to this file"
    );

    // Settings that are not for this server must not change anything.
    let settings = json!({ "sealconf": { "template": "shared.slcft" } });
    for settings in [settings, json!({})] {
        editor.notify(
            "workspace/didChangeConfiguration",
            json!({ "settings": settings }),
        );
    }
    assert_eq!(editor.mistakes("other.slcf"), [""; 0]);
    editor.change("other.slcf", "a = 2;");
    assert_eq!(editor.mistakes("other.slcf"), [""; 0]);

    // Compiled files are not checked, and unsaved ones have no template.
    editor.open("game.slcfc", "nonsense");
    editor.change("other.slcf", "a = ;");
    assert!(editor.mistakes("other.slcf")[0].starts_with("0:4-5 "));
    editor.stop();
}

#[test]
fn shows_causes() {
    let files = [("game.slcft", "u8 a; u8 b = a * 2;")];
    for related in [false, true] {
        let publish = json!({ "relatedInformation": related });
        let capabilities = json!({ "textDocument": { "publishDiagnostics": publish } });
        let name = format!("causes {related}");
        let mut editor = Editor::start(&name, &files, json!({ "capabilities": capabilities }));
        editor.open("game.slcf", "\na = 200;");
        let params = editor.published("game.slcf");
        assert_eq!(params["version"], 1);
        let found = &params["diagnostics"][0];
        let message = found["message"].as_str().unwrap();
        assert!(message.starts_with("game.slcft:1:"), "{message}");
        assert_eq!(found["range"]["start"]["line"], 1);
        assert_eq!(message.contains("\nnote: 2:"), !related, "{message}");
        if related {
            let places = found["relatedInformation"].as_array().unwrap();
            assert_eq!(places.len(), 2);
            assert!(
                places[0]["location"]["uri"]
                    .as_str()
                    .unwrap()
                    .ends_with("/game.slcft")
            );
            assert_eq!(places[1]["location"]["uri"], editor.uri("game.slcf"));
        }
        editor.stop();
    }
}

#[test]
fn suggests_and_describes() {
    let hover = json!({ "contentFormat": ["markdown", "plaintext"] });
    let capabilities = json!({ "textDocument": { "hover": hover } });
    let files = [("game.slcft", "obj o.[a, \"b c\"] = { u8 x = 1 in 0..3; }")];
    let mut editor = Editor::start("suggest", &files, json!({ "capabilities": capabilities }));
    editor.open("game.slcf", "// 😀\r\no.\r\n");
    editor.mistakes("game.slcf");
    let at = |editor: &Editor, file: &str, line: u32, character: u32| {
        let position = json!({ "line": line, "character": character });
        json!({ "textDocument": { "uri": editor.uri(file) }, "position": position })
    };

    let params = at(&editor, "game.slcf", 1, 2);
    let found = editor.request("textDocument/completion", params)["result"].clone();
    assert_eq!(found.as_array().unwrap().len(), 2);
    assert_eq!(found[1]["label"], "b c");
    assert_eq!(found[1]["insertText"], "\"b c\"");
    assert_eq!(found[1]["detail"], "obj");

    // The last good version of an open template is used while it has mistakes.
    editor.open("game.slcft", "obj o.[a] = { u16 x; }");
    editor.mistakes("game.slcf");
    editor.mistakes("game.slcft");
    editor.change("game.slcft", "obj o.[a] = { u16 x; } u8");
    editor.mistakes("game.slcf");
    editor.mistakes("game.slcft");
    editor.change("game.slcf", "o.\"a\".x = 1;");
    editor.mistakes("game.slcf");
    let params = at(&editor, "game.slcf", 0, 6);
    let found = editor.request("textDocument/hover", params)["result"].clone();
    let text = "```sealconf\nu16 o.a.x\n```\n\nRequired: it has no default.";
    assert_eq!(
        found["contents"],
        json!({ "kind": "markdown", "value": text })
    );
    assert_eq!(
        found["range"]["start"],
        json!({ "line": 0, "character": 6 })
    );
    assert_eq!(found["range"]["end"], json!({ "line": 0, "character": 7 }));

    let params = at(&editor, "game.slcf", 0, 6);
    let found = editor.request("textDocument/definition", params)["result"].clone();
    assert_eq!(found.as_array().unwrap().len(), 1);
    assert_eq!(found[0]["uri"], editor.uri("game.slcft"));
    assert_eq!(
        found[0]["range"]["start"],
        json!({ "line": 0, "character": 18 })
    );
    assert_eq!(
        found[0]["range"]["end"],
        json!({ "line": 0, "character": 19 })
    );

    // Not a config, no such file, and no such line.
    editor.open("game.slcfc", "o{}");
    for (file, line) in [("game.slcfc", 0), ("none.slcf", 0), ("game.slcf", 9)] {
        let params = at(&editor, file, line, 99);
        let places = editor.request("textDocument/definition", params.clone());
        assert_eq!(places["result"], json!([]));
        assert_eq!(
            editor.request("textDocument/hover", params.clone())["result"],
            Value::Null
        );
        assert_eq!(
            editor.request("textDocument/completion", params)["result"],
            json!([])
        );
    }
    editor.stop();
}

#[test]
fn follows_the_protocol() {
    let mut editor = Editor::start("protocol", &[], json!({}));
    editor.send_raw("{");
    assert_eq!(editor.receive()["error"]["code"], -32700);
    assert_eq!(
        editor.request("textDocument/rename", json!({}))["error"]["code"],
        -32601
    );
    assert_eq!(
        editor.request("initialize", json!({}))["error"]["code"],
        -32600
    );
    editor.notify("$/unknown", json!({}));
    editor.notify("textDocument/didOpen", json!([]));
    editor.send_raw("[]");
    editor.stop();

    // Losing the editor without a shutdown is a failure, but must not hang.
    let mut editor = Editor::start("lost", &[], json!({}));
    drop(editor.input);
    assert!(!editor.server.wait().unwrap().success());
}

#[test]
fn mistakes_in_imported_files() {
    let files = [
        ("game.slcft", "u8 a; u8 b = a * 2; u8 c = 0;"),
        ("part.slcf", "\na = 300;"),
    ];
    let mut editor = Editor::start("imports", &files, json!({}));
    // Shown at the import, because that file may not be open.
    editor.open("game.slcf", "c = 1;\nimport(\"./part.slcf\");");
    assert_eq!(
        editor.mistakes("game.slcf"),
        [
            "1:0-6 part.slcf:2:5: `a`: 300 does not fit in `u8` (0 to 255)
note: 2:1: imported here"
        ]
    );
    fs::write(editor.folder.join("part.slcf"), "a = 200;").unwrap();
    editor.change("game.slcf", "\nimport(\"./part.slcf\");");
    assert_eq!(
        editor.mistakes("game.slcf"),
        [
            "1:0-6 game.slcft:1:14: `b`: 400 does not fit in `u8` (0 to 255)
note: part.slcf:1:5: `a` is set to 200 here
note: 2:1: imported here"
        ]
    );
    editor.stop();
}

fn at(editor: &Editor, file: &str, line: u32, character: u32) -> Value {
    let position = json!({ "line": line, "character": character });
    json!({ "textDocument": { "uri": editor.uri(file) }, "position": position })
}

#[test]
fn checks_an_imported_file_in_its_place() {
    let files = [
        (
            "game.slcft",
            "u8 top = 0; obj users.[*] { u8 level; string name = $key; }",
        ),
        ("game.slcf", "users.[a, b] = import(\"./users/one.slcf\");"),
        ("users/one.slcf", "level = 1;"),
        // Not searched.
        ("node_modules/x.slcft", "u8 x;"),
        ("node_modules/x.slcf", "import(\"../users/one.slcf\");"),
    ];
    let mut editor = Editor::start("imported", &files, json!({}));
    let one = "users/one.slcf";
    editor.open(one, "level = 1;");
    assert_eq!(editor.mistakes(one), [""; 0]);
    editor.change(one, "local u8 x = 999;\nlevel = 300; typo = 1;");
    assert_eq!(
        editor.mistakes(one),
        [
            "0:13-16 `x`: 999 does not fit in `u8` (0 to 255)\nnote: game.slcf:1:16: imported here",
            "1:8-11 `users.a.level`: 300 does not fit in `u8` (0 to 255)\nnote: game.slcf:1:16: imported here",
            "1:8-11 `users.b.level`: 300 does not fit in `u8` (0 to 255)\nnote: game.slcf:1:16: imported here",
            "1:13-17 unknown field `users.a.typo`\nnote: game.slcf:1:16: imported here",
            "1:13-17 unknown field `users.b.typo`\nnote: game.slcf:1:16: imported here",
        ]
    );

    // Names are found from the place of the import, even while this file is broken.
    editor.change(one, "le");
    assert!(editor.mistakes(one)[0].starts_with("0:"));
    let params = at(&editor, one, 0, 2);
    let found = editor.request("textDocument/completion", params)["result"].clone();
    let labels: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["level", "name", "local", "import"]);

    // An open file counts as it is in the editor. Both are checked after each change.
    editor.open("game.slcf", "users.a = import(\"./users/one.slcf\");");
    let both = |editor: &mut Editor| {
        let (first, second) = (editor.receive(), editor.receive());
        let show = |message: &Value| {
            let found = message["params"]["diagnostics"].as_array().unwrap().iter();
            found
                .map(|d| d["message"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(first["params"]["uri"], editor.uri("game.slcf"));
        assert_eq!(second["params"]["uri"], editor.uri(one));
        (show(&first), show(&second))
    };
    both(&mut editor);
    editor.change(one, "typo = 1;");
    let (main, own) = both(&mut editor);
    assert_eq!(
        own,
        ["unknown field `users.a.typo`\nnote: game.slcf:1:11: imported here"]
    );
    assert!(
        main[1].starts_with("one.slcf:1:1: unknown field `users.a.typo`"),
        "{main:?}"
    );
    assert_eq!(
        main[0],
        "new key \"a\" in `users` is missing required field `level`"
    );

    // Setting a field twice shows in both files.
    editor.change(one, "level = 1;");
    both(&mut editor);
    editor.change(
        "game.slcf",
        "users.a = { import(\"./users/one.slcf\"); level = 2; }",
    );
    let (main, own) = both(&mut editor);
    assert_eq!(
        main,
        ["`users.a.level` is already set in another file\nnote: one.slcf:1:1: set here"]
    );
    assert_eq!(
        own,
        ["game.slcf:1:41: `users.a.level` is already set in another file\nnote: 1:1: set here"]
    );

    // The place is remembered while the other file has a mistake.
    editor.change(
        "game.slcf",
        "users.a = import(\"./users/one.slcf\"); users.",
    );
    let (_, own) = both(&mut editor);
    assert_eq!(
        own,
        [
            "only the syntax was checked, because `game.slcf`, which imports this file, has a mistake"
        ]
    );
    let params = at(&editor, one, 0, 1);
    let found = editor.request("textDocument/hover", params)["result"].clone();
    assert!(
        found["contents"]["value"]
            .as_str()
            .unwrap()
            .starts_with("u8 users.a.level"),
        "{found}"
    );

    // Without an import, the file is on its own again.
    editor.change("game.slcf", "top = 1;");
    let (_, own) = both(&mut editor);
    assert_eq!(
        own,
        ["only the syntax was checked, because `one.slcft` was not found next to this file"]
    );
    editor.stop();
}

#[test]
fn checks_an_imported_file_in_every_config() {
    let files = [
        ("a.slcft", "u8 x;"),
        ("a.slcf", "import(\"./middle.slcf\");"),
        ("b.slcft", "string x;"),
        ("b.slcf", "import(\"./part.slcf\");"),
        ("middle.slcf", "import(\"./part.slcf\");"),
    ];
    let mut editor = Editor::start("every", &files, json!({}));
    fs::write(editor.folder.join("part.slcf"), "").unwrap();
    editor.open("part.slcf", "x = true; y = 1;");
    let notes = "note: middle.slcf:1:1: imported here\nnote: a.slcf:1:1: imported here";
    let other = "note: b.slcf:1:1: imported here";
    assert_eq!(
        editor.mistakes("part.slcf"),
        [
            format!("0:4-8 `x`: expected `u8`, found a bool (when imported by a.slcf)\n{notes}"),
            format!("0:10-11 unknown field `y` (when imported by a.slcf)\n{notes}"),
            format!(
                "0:4-8 `x`: expected `string`, found a bool (when imported by b.slcf)\n{other}"
            ),
            format!("0:10-11 unknown field `y` (when imported by b.slcf)\n{other}"),
        ]
    );
    // A template of its own comes first.
    fs::write(editor.folder.join("part.slcft"), "bool x; u8 y;").unwrap();
    editor.notify("workspace/didChangeWatchedFiles", json!({ "changes": [] }));
    assert_eq!(editor.mistakes("part.slcf"), [""; 0]);
    editor.stop();
}

#[test]
fn allowed_values_in_quotes() {
    let template = "string a in [\"low\", \"x-high\"]; u8[] b each in [1, 2];";
    let files = [("main.slcft", template)];
    let mut editor = Editor::start("values", &files, json!({}));
    let mut complete = |text: &str, character: u32| {
        editor.open("main.slcf", text);
        editor.mistakes("main.slcf");
        let params = at(&editor, "main.slcf", 0, character);
        editor.request("textDocument/completion", params)["result"].clone()
    };
    let found = complete("a = \"x-h\";", 8);
    let range = json!({
        "start": { "line": 0, "character": 5 },
        "end": { "line": 0, "character": 8 },
    });
    assert_eq!(found.as_array().unwrap().len(), 2);
    assert_eq!(found[1]["textEdit"]["range"], range);
    assert_eq!(found[1]["textEdit"]["newText"], "x-high");
    assert_eq!(complete("a = ", 4)[1]["insertText"], "\"x-high\"");
    assert_eq!(complete("b = [", 5)[0]["insertText"], "1");
    editor.stop();
}

#[test]
fn paths_in_imports() {
    let files = [
        ("main.slcft", "u8 x = 0;"),
        ("parts/a b.slcf", ""),
        ("parts/other.txt", ""),
        ("parts/more/c.slcf", ""),
    ];
    let mut editor = Editor::start("paths", &files, json!({}));
    let mut complete = |text: &str| {
        editor.open("main.slcf", text);
        editor.mistakes("main.slcf");
        let params = at(&editor, "main.slcf", 0, text.encode_utf16().count() as u32);
        let found = editor.request("textDocument/completion", params)["result"].clone();
        let show = |item: &Value| {
            let start = &item["textEdit"]["range"]["start"]["character"];
            format!("{start} {}", item["textEdit"]["newText"].as_str().unwrap())
        };
        found
            .as_array()
            .unwrap()
            .iter()
            .map(show)
            .collect::<Vec<_>>()
    };
    assert_eq!(complete("import(\""), ["8 ../", "8 ./"]);
    assert_eq!(complete("import(\"./"), ["10 parts/"]);
    assert_eq!(complete("import(\"./pa"), ["10 parts/"]);
    assert_eq!(complete("import(\"./parts/"), ["16 a b.slcf", "16 more/"]);
    assert_eq!(complete("import(\"/"), [""; 0]);
    assert_eq!(complete("import(\"./none/"), [""; 0]);

    editor.open(
        "main.slcf",
        "import(\"./parts/a b.slcf\"); import(\"./gone\");",
    );
    editor.mistakes("main.slcf");
    let params = at(&editor, "main.slcf", 0, 12);
    let found = editor.request("textDocument/definition", params)["result"].clone();
    assert_eq!(found[0]["uri"], editor.uri("parts/a b.slcf"));
    let params = at(&editor, "main.slcf", 0, 40);
    let found = editor.request("textDocument/definition", params)["result"].clone();
    assert_eq!(found, json!([]));
    editor.stop();
}
