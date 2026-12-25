//! What the tests of the engine share.
#![allow(dead_code)]
use ekcad_core::design::BodyId;
use ekcad_core::shape::Kind;
use ekcad_view::camera::Camera;
use ekcad_view::engine::{Command, Phase, State, What, start};
use ekcad_view::gpu::Gpu;
use glam::{Vec2, Vec3};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

pub const SIZE: Vec2 = Vec2::new(1200.0, 800.0);

pub struct App {
    pub tx: Sender<Command>,
    pub states: Receiver<State>,
    pub last: State,
    pub folder: PathBuf,
}

impl App {
    pub fn new(folder: &Path) -> Self {
        let (s, states) = channel();
        let tx = start(Gpu::instance(), None, SIZE.as_uvec2(), folder.into(), move |st| drop(s.send(st.clone()))).unwrap();
        Self { tx, states, last: State::default(), folder: folder.into() }
    }
    pub fn send(&self, c: Command) {
        self.tx.send(c).unwrap();
    }
    pub fn until(&mut self, what: &str, ok: impl Fn(&State) -> bool) -> State {
        while !ok(&self.last) {
            self.last = self
                .states
                .recv_timeout(Duration::from_secs(20))
                .unwrap_or_else(|_| panic!("never happened: {what}. Last state: {:#?}", self.last));
        }
        self.last.clone()
    }
    /// Waits until everything sent so far is done and shown.
    pub fn settle(&mut self) -> State {
        // A screenshot is answered in order, so earlier commands are finished.
        self.shot("settle");
        while let Ok(s) = self.states.try_recv() {
            self.last = s;
        }
        self.until("settled", |s| s.busy.is_none())
    }
    pub fn act(&mut self, c: Command) -> State {
        self.send(c);
        self.settle()
    }
    /// The starting view. The camera takes a moment to get there.
    pub fn home(&mut self) -> State {
        self.send(Command::ResetView);
        std::thread::sleep(Duration::from_millis(400));
        self.settle()
    }
    pub fn point(&self, phase: Phase, at: Vec2, shift: bool) {
        self.send(Command::Pointer { phase, x: at.x, y: at.y, button: 0, shift, alt: false, pressure: 0.5 });
    }
    pub fn drag(&mut self, from: Vec2, to: Vec2) -> State {
        self.point(Phase::Hover, from, false);
        self.point(Phase::Down, from, false);
        for i in 1..=20 {
            self.point(Phase::Move, from.lerp(to, i as f32 / 20.0), false);
        }
        self.point(Phase::Up, to, false);
        self.settle()
    }
    pub fn click(&mut self, at: Vec2, shift: bool) -> State {
        self.point(Phase::Hover, at, shift);
        self.point(Phase::Down, at, shift);
        self.point(Phase::Up, at, shift);
        self.settle()
    }
    pub fn add(&mut self, kind: Kind, at: Option<Vec2>, color: u8) -> BodyId {
        let s = self.act(Command::Add { what: What::Shape(kind), at: at.map(|p| p.into()), color });
        assert_eq!(s.selection.len(), 1);
        BodyId(s.selection[0].0, s.selection[0].1)
    }
    pub fn select(&mut self, ids: &[BodyId]) -> State {
        self.act(Command::Select { ids: ids.to_vec(), extend: false })
    }
    pub fn set(&mut self, id: BodyId, field: &str, value: f64) -> State {
        self.act(Command::SetShape { id, field: field.into(), value })
    }
    pub fn shot(&self, name: &str) -> Vec<u8> {
        let dir = std::env::var("EKCAD_SHOTS").map(PathBuf::from).unwrap_or_else(|_| self.folder.clone());
        let path = dir.join(format!("ekcad-{name}.png"));
        let (reply, done) = channel();
        self.send(Command::Screenshot { path: path.clone(), reply });
        done.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
        std::fs::read(path).unwrap()
    }
}

/// Where a place in the scene appears with the starting camera.
pub fn at(x: f32, y: f32, z: f32) -> Vec2 {
    Camera::default().project(Vec3::new(x, y, z), SIZE).unwrap()
}
pub fn near(a: [f64; 3], b: [f64; 3], by: f64) {
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= by), "{a:?} is not {b:?}");
}
pub fn position(s: &State) -> [f64; 3] {
    s.details.as_ref().unwrap().position
}
pub fn size(s: &State) -> [f64; 3] {
    s.details.as_ref().unwrap().size
}
