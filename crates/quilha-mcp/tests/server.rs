//! The program itself, spoken to as an MCP client does: one JSON-RPC message
//! per line.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Value, json};

const PATIENCE: Duration = Duration::from_secs(300);

/// A project in a folder of its own, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("quilha-mcp-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Client {
    process: Child,
    input: Option<ChildStdin>,
    /// Every line of stdout, already known to be a message.
    messages: Receiver<Value>,
    log: Option<JoinHandle<String>>,
    /// What stdout must never show.
    secret: String,
    next: u64,
}

impl Client {
    fn start(project: &Path, log: &str) -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_quilha-mcp"))
            .arg("--project")
            .arg(project)
            .env("QUILHA_LOG", log)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let mut errors = process.stderr.take().unwrap();
        let (send, messages) = channel();
        thread::spawn(move || {
            for line in output.lines() {
                let line = line.unwrap();
                let message: Value =
                    serde_json::from_str(&line).unwrap_or_else(|_| json!({"not a message": line}));
                if send.send(message).is_err() {
                    break;
                }
            }
        });
        let log = thread::spawn(move || {
            let mut text = Vec::new();
            errors.read_to_end(&mut text).unwrap();
            String::from_utf8_lossy(&text).into_owned()
        });
        let folder = project.file_name().unwrap().to_string_lossy();
        Self {
            input: process.stdin.take(),
            process,
            messages,
            log: Some(log),
            secret: folder.into_owned(),
            next: 0,
        }
    }

    /// Started and introduced.
    fn open(project: &Path, log: &str) -> Self {
        let mut client = Self::start(project, log);
        let hello = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"},
            }),
        );
        let instructions = hello["result"]["instructions"].as_str().unwrap();
        for tool in ["open_scene", "apply", "screenshot", "save_scene"] {
            assert!(instructions.contains(tool), "{instructions}");
        }
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
        client
    }

    fn send(&mut self, line: &str) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{line}").unwrap();
        input.flush().unwrap();
    }

    /// Sends a request without waiting, and returns its id.
    fn ask(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.send(&request.to_string());
        id
    }

    fn receive(&self) -> Value {
        let message = self.messages.recv_timeout(PATIENCE).unwrap();
        assert_eq!(message["jsonrpc"], "2.0", "{message}");
        let text = message.to_string();
        assert!(!text.contains(&self.secret), "{text}");
        message
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.ask(method, params);
        let answer = self.receive();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let params = json!({"name": tool, "arguments": arguments});
        self.request("tools/call", params)["result"].take()
    }

    /// The data of a call that must work.
    fn done(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.call(tool, arguments);
        assert_ne!(result["isError"], true, "{tool}: {result}");
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// The message of a call that must fail.
    fn refused(&mut self, tool: &str, arguments: Value) -> String {
        let result = self.call(tool, arguments);
        assert_eq!(result["isError"], true, "{tool}: {result}");
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    /// Closes stdin, and waits for the program to end by itself.
    fn close(mut self) -> (ExitStatus, Vec<Value>, String) {
        self.input = None;
        let start = Instant::now();
        let status = loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                break status;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "it did not end");
            thread::sleep(Duration::from_millis(20));
        };
        let left = self.messages.iter().collect();
        let log = self.log.take().unwrap().join().unwrap();
        (status, left, log)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The picture of a result, or `None` where there is no GPU and nobody asked for
/// one.
fn picture(result: &Value) -> Option<Vec<u8>> {
    if result["isError"] == true {
        assert!(std::env::var("QUILHA_REQUIRE_GPU").is_err(), "{result}");
        eprintln!("SKIPPED: {result}");
        return None;
    }
    let content = result["content"].as_array().unwrap();
    let image = content.iter().find(|part| part["type"] == "image").unwrap();
    assert_eq!(image["mimeType"], "image/png");
    let data = image["data"].as_str().unwrap();
    Some(BASE64_STANDARD.decode(data).unwrap())
}

#[test]
fn stdout_has_only_messages_even_with_the_log_open() {
    let folder = Folder::new("log");
    fs::write(folder.file("broken.ron"), "(version: 1, entities: [oops])").unwrap();
    let mut client = Client::open(&folder.0, "debug");

    let listed = client.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "apply",
            "bake",
            "check",
            "inspect",
            "list_files",
            "new_scene",
            "open_scene",
            "play",
            "profile",
            "save_scene",
            "schema",
            "screenshot"
        ]
    );
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        assert!(tool["description"].as_str().unwrap().len() > 60, "{name}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        let hints = &tool["annotations"];
        let writes = ["apply", "bake", "new_scene", "open_scene", "save_scene"];
        assert_eq!(hints["readOnlyHint"], !writes.contains(&name), "{name}");
        assert_eq!(hints["openWorldHint"], false, "{name}");
        // What can lose something: the list of `apply` can be undone.
        if writes.contains(&name) {
            assert_eq!(hints["destructiveHint"], name != "apply", "{name}");
        }
    }

    // Garbage has no answer, and does not end the session.
    client.send("this is not JSON");
    let unknown = client.request("tools/call", json!({"name": "format_disk"}));
    assert!(unknown["error"].is_object(), "{unknown}");
    let error = client.refused("open_scene", json!({"path": "a.ron", "discard": true}));
    assert!(error.contains("discard_changes"), "{error}");
    let error = client.refused("inspect", json!({}));
    assert!(error.contains("open_scene"), "{error}");
    let error = client.refused("open_scene", json!({"path": "broken.ron"}));
    assert!(error.contains("broken.ron:1:"), "{error}");
    client.refused("open_scene", json!({"path": "../a.ron"}));
    client.refused("open_scene", json!({"path": "missing.ron"}));

    let schema = client.done("schema", json!({}));
    assert!(schema["components"].as_array().unwrap().len() > 10);
    client.done("new_scene", json!({"path": "scenes/a.ron"}));
    let missing = json!([{"Create": {"name": "Ship", "components": [
        {"Model": {"path": "../ship.glb"}}]}}]);
    client.done("apply", json!({"commands": missing}));
    let checked = client.done("check", json!({}));
    assert_eq!(checked["ok"], false);
    client.refused("play", json!({}));
    client.refused("screenshot", json!({}));
    client.done(
        "apply",
        json!({"commands": ["Undo", {"Create": {"name": "Box", "components": [
        {"Shape": "Cube"}, {"BoxCollider": {}}, {"Body": "Dynamic"}]}}]}),
    );
    let report = client.done("play", json!({"steps": 60}));
    assert!(report["entities"][0]["position"][1].as_f64().unwrap() < -4.0);
    let shot = client.call("screenshot", json!({"width": 64, "height": 36}));
    if let Some(png) = picture(&shot) {
        assert!(png.starts_with(b"\x89PNG"));
        let profile = json!({"width": 64, "height": 36, "frames": 2});
        assert_eq!(client.done("profile", profile)["frames"], 2);
    }
    client.done("save_scene", json!({}));
    assert!(folder.file("scenes/a.ron").is_file());

    let (status, left, log) = client.close();
    assert!(status.success(), "{log}");
    assert_eq!(left, Vec::<Value>::new());
    assert!(log.contains("DEBUG"), "the log was not open");
}

#[test]
fn closing_stdin_ends_the_program_even_in_the_middle_of_something() {
    let folder = Folder::new("close");
    // Before saying anything.
    let (status, _, log) = Client::start(&folder.0, "info").close();
    assert!(status.success(), "{log}");

    let mut client = Client::open(&folder.0, "info");
    client.done("new_scene", json!({"path": "a.ron"}));
    // Enough boxes on each other to keep physics busy for minutes.
    let mut commands = vec![json!({"Create": {"name": "Floor", "components": [
        {"Transform": {"scale": [90, 1, 90]}}, {"BoxCollider": {}}]}})];
    commands.extend((0..900).map(|i| {
        let place = [i % 10, 1 + i / 100, i / 10 % 10];
        json!({"Create": {"name": "Box", "components": [
            {"Transform": {"position": place}}, {"BoxCollider": {}}, {"Body": "Dynamic"}]}})
    }));
    client.done("apply", json!({"commands": commands}));
    client.ask("tools/call", json!({"name": "save_scene", "arguments": {}}));
    client.ask(
        "tools/call",
        json!({"name": "play", "arguments": {"steps": 18000}}),
    );
    let late = json!({"name": "save_scene", "arguments": {"path": "late.ron"}});
    client.ask("tools/call", late);
    let (status, left, log) = client.close();
    assert!(status.success(), "{log}");
    // Only the save had the time to answer.
    assert_eq!(left.len(), 1, "{left:?}");

    let files: Vec<_> = fs::read_dir(&folder.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, ["a.ron"]);
    let saved = fs::read_to_string(folder.file("a.ron")).unwrap();
    assert!(saved.ends_with(")\n") && saved.contains("box-900"));
}

/// The same room is made in the editor, which compares with the same file.
#[test]
fn a_room_made_with_the_tools_is_the_reference_byte_by_byte() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let commands = fs::read_to_string(data.join("proof-room.json")).unwrap();
    let commands: Value = serde_json::from_str(&commands).unwrap();
    let folder = Folder::new("room");
    fs::create_dir(folder.file("assets")).unwrap();
    let boat = data.join("../../../../demos/model/assets/boat.glb");
    fs::copy(boat, folder.file("assets/boat.glb")).unwrap();

    let mut client = Client::open(&folder.0, "info");
    client.done("new_scene", json!({"path": "scenes/proof-room.ron"}));
    let files = client.done("list_files", json!({}));
    assert_eq!(files["files"][0]["model_path"], "../assets/boat.glb");
    client.done("apply", json!({"commands": commands}));
    let checked = client.done("check", json!({}));
    assert_eq!(checked["ok"], true, "{checked}");
    let saved = client.done("save_scene", json!({}));
    assert_eq!(saved["path"], "scenes/proof-room.ron");

    let made = fs::read_to_string(folder.file("scenes/proof-room.ron")).unwrap();
    let reference = data.join("../../../../demos/model/scenes/proof-room.ron");
    if std::env::var("QUILHA_UPDATE_GOLDEN").is_ok() {
        fs::write(&reference, &made).unwrap();
    }
    let expected = fs::read_to_string(&reference).unwrap();
    assert!(
        made == expected,
        "the room differs from {}",
        reference.display()
    );

    // It can be played: the player walks to the table and what is loose stays put.
    let script = "(version: 1, steps: [(count: 60, hold: [Forward])])";
    let report = client.done("play", json!({"script": script, "steps": 90}));
    assert_eq!(report["walker"]["grounded"], true, "{report}");
    assert!(
        report["walker"]["position"][0].as_f64().unwrap() < 1.0,
        "{report}"
    );
    let crates = report["entities"].as_array().unwrap();
    assert_eq!(crates.len(), 2, "{report}");
    for (body, height) in crates.iter().zip([0.3, 0.8]) {
        let found = body["position"][1].as_f64().unwrap();
        assert!((found - height).abs() < 0.02, "{report}");
    }

    let views = [
        ("room", json!({})),
        (
            "room-corner",
            json!({"camera": {"position": [2.7, 2.4, -2.2], "target": [-1, 0.6, 0.5]}}),
        ),
        (
            "room-outside",
            json!({"camera": {"position": [5, 3.5, 9], "target": [0, 1, 0]}}),
        ),
    ];
    for (name, arguments) in views {
        let Some(png) = picture(&client.call("screenshot", arguments)) else {
            return;
        };
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.png"));
        fs::write(path, png).unwrap();
    }
    assert!(client.close().0.success());
}
