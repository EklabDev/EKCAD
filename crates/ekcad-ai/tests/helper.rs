//! The helper as an AI app starts it: a program that is spoken to in MCP.
use ekcad_view::engine::{AiEdit, Command, start};
use ekcad_view::gpu::Gpu;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

struct Client {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
    id: u64,
    /// Newer clients say who they are with every call instead of once.
    meta: Option<Value>,
}

impl Client {
    fn new(folder: &Path) -> Self {
        // Examples are built next to the tests.
        let mut at = std::env::current_exe().unwrap();
        let helper = loop {
            assert!(at.pop(), "the example `helper` is not built");
            let found = [at.join("examples/helper"), at.join("helper")].into_iter().find(|p| p.is_file());
            if let Some(p) = found {
                break p;
            }
        };
        let mut child = std::process::Command::new(helper).arg(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (to, from) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        Self { child, to, from, id: 0, meta: None }
    }
    fn say(&mut self, v: Value) {
        let to = self.to.as_mut().unwrap();
        writeln!(to, "{v}").unwrap();
        to.flush().unwrap();
    }
    fn ask(&mut self, method: &str, mut params: Value) -> Value {
        self.id += 1;
        if let Some(m) = &self.meta {
            params["_meta"] = m.clone();
        }
        self.say(json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(self.from.read_line(&mut line).unwrap() > 0, "the helper stopped");
            // Nothing else may ever be written there.
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["id"] == self.id {
                return v;
            }
        }
    }
    fn hello(&mut self) -> Value {
        let v = self.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test-client", "title": "Test Client", "version": "1"}}));
        self.say(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        v
    }
    fn call(&mut self, tool: &str, args: Value) -> (bool, Value) {
        let v = self.ask("tools/call", json!({"name": tool, "arguments": args}));
        (v["result"]["isError"] == true, v["result"]["content"].clone())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // It has to stop by itself once nobody talks to it.
        self.to = None;
        for _ in 0..100 {
            if self.child.try_wait().unwrap().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        if !std::thread::panicking() {
            panic!("the helper did not stop");
        }
    }
}

fn open(folder: &Path) -> Sender<Command> {
    let (s, states) = channel();
    let tx = start(Gpu::instance(), None, glam::UVec2::new(400, 300), folder.into(), move |st| _ = s.send(st.ai.on)).unwrap();
    tx.send(Command::Ai { action: AiEdit::Switch { on: true } }).unwrap();
    while !states.recv_timeout(Duration::from_secs(20)).unwrap() {}
    tx
}

#[test]
fn talks_to_the_open_app() {
    let dir = tempfile::tempdir().unwrap();
    let mut c = Client::new(dir.path());
    let v = c.hello();
    assert_eq!(v["result"]["serverInfo"]["name"], "ekcad", "{v}");
    assert!(v["result"]["instructions"].as_str().unwrap().contains("start_request"));
    // It knows its tools even if EKCAD is not there.
    let tools = c.ask("tools/list", json!({}))["result"]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 27);
    let hint = |n: &str, h: &str| tools.iter().find(|t| t["name"] == n).unwrap()["annotations"][h].clone();
    assert!(hint("get_design", "readOnlyHint") == true && hint("delete", "destructiveHint") == true && hint("add_shapes", "destructiveHint") == false);
    let (failed, text) = c.call("get_design", json!({}));
    assert!(failed && text[0]["text"].as_str().unwrap().contains("switch it on"), "{text}");
    let tx = open(dir.path());
    let (failed, text) = c.call("add_shapes", json!({"shapes": [{"kind": "box", "name": "Ä \"box\""}]}));
    assert!(!failed && text[0]["text"].as_str().unwrap().contains("Ä \"box\""), "{text}");
    let (failed, seen) = c.call("take_picture", json!({"width": 300, "height": 200}));
    assert!(!failed && seen[1]["type"] == "image" && seen[1]["mimeType"] == "image/png" && seen[1]["data"].as_str().unwrap().starts_with("iVBOR"), "{}", seen[0]);
    let (failed, text) = c.call("place_bodies", json!({"ids": "b1", "positon": {"x": 1}}));
    assert!(failed && text[0]["text"].as_str().unwrap().contains("positon"), "{text}");
    assert_eq!(c.ask("tools/call", json!({"name": "fly", "arguments": {}}))["error"]["code"], -32602);
    // Closing EKCAD is not the end of the conversation.
    let (reply, done) = channel();
    tx.send(Command::Quit { reply }).unwrap();
    done.recv_timeout(Duration::from_secs(20)).unwrap();
    let (failed, text) = c.call("get_design", json!({}));
    assert!(failed && text[0]["text"].as_str().unwrap().contains("not open"), "{text}");
    // The next EKCAD has it on again, with a new key.
    let _tx = open(dir.path());
    assert!(!c.call("get_design", json!({})).0);
}

#[test]
fn newer_clients_need_no_hello() {
    let dir = tempfile::tempdir().unwrap();
    let _tx = open(dir.path());
    let mut c = Client::new(dir.path());
    c.meta = Some(json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "new-client", "version": "2"},
        "io.modelcontextprotocol/clientCapabilities": {}
    }));
    let v = c.ask("server/discover", json!({}));
    assert!(v["result"]["supportedVersions"].as_array().is_some_and(|l| l.contains(&json!("2026-07-28"))), "{v}");
    let v = c.ask("tools/list", json!({}));
    assert!(v["result"]["resultType"] == "complete" && v["result"]["ttlMs"].is_number() && v["result"]["cacheScope"].is_string(), "{}", v.to_string().chars().take(300).collect::<String>());
    assert!(!c.call("get_design", json!({})).0);
}
