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
            fs::write(folder.join(file), text).unwrap();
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
