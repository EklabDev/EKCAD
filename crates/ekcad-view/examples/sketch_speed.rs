//! How quickly a busy sketch answers the pointer.
//! cargo run --release -p ekcad-view --example sketch_speed
use ekcad_view::engine::{Command, start};
use ekcad_view::gpu::Gpu;
use glam::UVec2;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const SIZE: UVec2 = UVec2::new(1200, 800);

struct App {
    tx: Sender<Command>,
    states: Receiver<Value>,
    last: Value,
    shot: std::path::PathBuf,
    /// What the check itself takes.
    alone: f64,
}
impl App {
    fn send(&self, v: Value) {
        self.tx.send(serde_json::from_value(v).unwrap()).unwrap();
    }
    /// Waits for the picture as well, so this is the whole way to the screen.
    fn settle(&mut self) {
        let (tx, rx) = channel();
        self.tx.send(Command::Screenshot { path: self.shot.clone(), reply: tx }).unwrap();
        rx.recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
        while let Ok(s) = self.states.try_recv() {
            self.last = s;
        }
        while !self.last["busy"].is_null() {
            self.last = self.states.recv_timeout(Duration::from_secs(30)).unwrap();
        }
    }
    fn point(&self, phase: &str, x: f32, y: f32) {
        self.send(json!({"type": "pointer", "phase": phase, "x": x, "y": y, "button": 0, "shift": false, "alt": false, "pressure": 0.5}));
    }
    fn measure(&mut self, what: &str, n: usize, mut act: impl FnMut(&App, usize)) {
        let mut times: Vec<f64> = (0..n)
            .map(|i| {
                let t = Instant::now();
                act(self, i);
                self.settle();
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("  {what:34} {:7.1} ms typical, {:7.1} ms worst", (times[n / 2] - self.alone).max(0.0), times[n - 1] - self.alone);
        if self.alone == 0.0 {
            self.alone = times[n / 2];
        }
    }
}

fn main() {
    let dir = std::env::temp_dir().join(format!("ekcad-speed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (rows, text) in [(3, ""), (10, ""), (18, ""), (3, "The quick brown fox jumps over the lazy dog")] {
        let (s, states) = channel();
        let tx = start(Gpu::instance(), None, SIZE, dir.clone(), move |st| drop(s.send(serde_json::to_value(st).unwrap()))).unwrap();
        let mut app = App { tx, states, last: Value::Null, shot: dir.join("shot.png"), alone: 0.0 };
        app.send(json!({"type": "startSketch", "on": "bed"}));
        app.settle();
        println!("\n{rows} x {rows} circles, {} rectangles, {} letters", rows, text.len());
        app.measure("(the check itself, taken off below)", 20, |_, _| {});
        app.send(json!({"type": "draw", "action": {"do": "tool", "tool": "circle"}}));
        for i in 0..rows * rows {
            let (x, y) = (560.0 + 60.0 * (i % rows) as f32, 160.0 + 60.0 * (i / rows) as f32);
            app.point("down", x, y);
            app.point("up", x, y);
            app.point("down", x + 18.0, y);
            app.point("up", x + 18.0, y);
        }
        app.send(json!({"type": "draw", "action": {"do": "tool", "tool": "rectangle"}}));
        for i in 0..rows {
            let y = 140.0 + 60.0 * i as f32;
            app.point("down", 240.0, y);
            app.point("up", 240.0, y);
            app.point("down", 480.0, y + 36.0);
            app.point("up", 480.0, y + 36.0);
        }
        if !text.is_empty() {
            app.send(json!({"type": "draw", "action": {"do": "settings", "settings":
                {"radius": "3", "distance": "2", "sides": 6, "text": text, "font": "Arial", "size": 5.0}}}));
            app.send(json!({"type": "draw", "action": {"do": "tool", "tool": "text"}}));
            app.point("down", 600.0, 600.0);
            app.point("up", 600.0, 600.0);
        }
        app.send(json!({"type": "draw", "action": {"do": "tool", "tool": "select"}}));
        app.settle();
        println!("  areas {}, free {}", app.last["sketch"]["areas"], app.last["sketch"]["left"]);
        app.measure("move the pointer", 40, |a, i| a.point("hover", 500.0 + i as f32 * 5.0, 300.0));
        app.point("down", 560.0, 160.0);
        app.measure("drag a circle", 40, |a, i| a.point("move", 560.0 - i as f32, 160.0 - i as f32));
        app.point("up", 520.0, 120.0);
        app.settle();
        app.send(json!({"type": "draw", "action": {"do": "tool", "tool": "line"}}));
        app.point("down", 200.0, 700.0);
        app.measure("line on the way", 40, |a, i| a.point("hover", 300.0 + i as f32 * 5.0, 720.0));
        app.send(json!({"type": "draw", "action": {"do": "escape"}}));
        app.measure("extrude everything, first look", 1, |a, _| {
            a.send(json!({"type": "make", "action": {"do": "begin", "kind": "extrude", "color": 3}}));
        });
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
