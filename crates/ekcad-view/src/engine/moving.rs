//! Mechanism mode: linkages and gears that run, in a flat view drawn by the
//! interface and in the 3D view next to it.

use super::*;
use ekcad_core::mechanism::*;
use ekcad_core::motion::{Blocked, Grip, Hit as Touch, Motion, Pose, adopt, arrange, pull, run_all};
use ekcad_core::parts::{self, Note, Parts, Screw};
use glam::DVec2;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Works out motions on a thread of its own, always only the newest one.
pub(super) enum News {
    Motion(Arc<Motion>),
    /// The real pieces, or why there are none.
    Pieces(Arc<Parts>, Option<String>),
}

pub(super) struct Mover {
    send: Sender<(u64, Mechanism)>,
    newest: Arc<AtomicU64>,
}

impl Mover {
    pub fn start(done: impl Fn(u64, News) + Send + 'static) -> Self {
        let (send, jobs) = channel::<(u64, Mechanism)>();
        let newest = Arc::new(AtomicU64::new(0));
        let seen = newest.clone();
        std::thread::spawn(move || {
            while let Ok(mut job) = jobs.recv() {
                while let Ok(next) = jobs.try_recv() {
                    job = next;
                }
                let stop = || seen.load(Ordering::Relaxed) != job.0;
                let work = std::panic::AssertUnwindSafe(|| run_all(&job.1, &stop));
                let motion = std::panic::catch_unwind(work).unwrap_or_default();
                if stop() {
                    continue;
                }
                let motion = Arc::new(motion);
                done(job.0, News::Motion(motion.clone()));
                let work = std::panic::AssertUnwindSafe(|| parts::build(&job.1, &motion, &stop));
                let made = std::panic::catch_unwind(work).unwrap_or_else(|_| Err("The pieces failed inside the geometry code.".into()));
                if !stop() {
                    let (made, failed) = made.map_or_else(|e| (Parts::default(), Some(e)), |p| (p, None));
                    done(job.0, News::Pieces(Arc::new(made), failed));
                }
            }
        });
        Self { send, newest }
    }

    fn ask(&self, id: u64, m: &Mechanism) {
        self.newest.store(id, Ordering::Relaxed);
        let _ = self.send.send((id, m.clone()));
    }
}

pub(super) struct Moving {
    /// None until there is something in it.
    pub step: Option<StepId>,
    pub picked: Vec<PartRef>,
    plane: Option<u32>,
    hot: Option<PartRef>,
    hot_plane: Option<u32>,
    hot_arrow: bool,
    playing: bool,
    /// Playing goes on after the drag.
    resume: bool,
    speed: f64,
    time: f64,
    clock: Instant,
    /// What the motion and the models below belong to.
    seen: Mechanism,
    asked: u64,
    motion: Arc<Motion>,
    /// Whether the motion is that of the mechanism as it is now.
    fresh: bool,
    /// Simple shapes, shown while the real ones are made, and used to pick.
    pub models: Rc<Vec<(PartRef, Look, Model)>>,
    /// The real pieces, what they belong to, and whether they are up to date.
    pub pieces: Rc<Vec<(Piece, Model)>>,
    parts: Arc<Parts>,
    rows: Vec<parts::Row>,
    failed: Option<String>,
    built: bool,
    /// All the room it takes up while it runs.
    area: Option<[DVec2; 2]>,
    /// Where it is while someone pulls at it.
    pulled: Option<Pose>,
    /// What they hold on to, since the start of the drag.
    grip: Option<Grip>,
    show_planes: bool,
    camera: Camera,
    pub follow: bool,
    drags: u64,
    /// Goes up when something moved that the interface has to ask for.
    tick: u64,
    /// Goes up when the views should show everything again.
    fits: u64,
}

/// Something of a mechanism to hold on to.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hold {
    Joint(u32),
    /// A link, and where it was grabbed as it is now.
    Link(u32, DVec2),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MechEdit {
    /// Opens a mechanism, or starts an empty one.
    Open { step: Option<StepId> },
    Close,
    Insert { template: Template },
    /// Gear pairs one after the other.
    AddTrain { stages: Vec<[u32; 2]> },
    AddBar { ends: Vec<End> },
    AddGear { at: End, teeth: u32, kind: GearKind, snap: f64 },
    AddRack { gear: u32, teeth: u32 },
    AddJoint { at: End, fixed: bool },
    /// Moves joints, which changes lengths. Gears snap to each other.
    Place { joints: Vec<(u32, DVec2)>, snap: f64 },
    /// Holds the motion still for a drag, and lets it go on.
    Grab,
    /// Moves the mechanism as it would by hand. Parts keep their shape.
    Pull { hold: Hold, to: DVec2 },
    Release,
    SetJoint { joint: Joint },
    SetLink { link: Link },
    SetGear { gear: Gear },
    SetLength { link: u32, length: f64 },
    Mesh { a: u32, b: u32, on: bool },
    Fasten { a: u32, b: u32 },
    Weld { from: u32, to: u32 },
    Remove { parts: Vec<PartRef> },
    /// Copies parts, a little to the side.
    Duplicate { parts: Vec<PartRef> },
    AddDrive { on: DriveOn },
    SetDrive { drive: Drive },
    RemoveDrive { drive: u32 },
    AddPlane,
    SetPlane { plane: Level },
    MovePlane { plane: u32, to: usize },
    RemovePlane { plane: u32 },
    Assign { parts: Vec<PartRef>, plane: u32 },
    /// Looks for planes on which nothing touches.
    Arrange,
    Settings { settings: Settings },
    Scale { by: f64 },
    /// Makes parts differ from the settings in one thing. Without a value they
    /// follow the settings again, and without a field in everything.
    Own { parts: Vec<PartRef>, field: Option<String>, #[serde(default)] value: serde_json::Value },
    /// A hole for a shaft from elsewhere, around the first joint.
    Bore { link: u32, bore: Option<Bore> },
    /// Pieces next to each other, as they are printed, or put together.
    Flat { on: bool },
    Pick { parts: Vec<PartRef>, plane: Option<u32>, extend: bool },
    ShowPlanes { on: bool },
    Play { on: bool },
    Speed { speed: f64 },
    Seek { time: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TouchRow {
    #[serde(flatten)]
    pub hit: Touch,
    pub names: [String; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MechState {
    pub step: Option<StepId>,
    pub mechanism: Mechanism,
    pub picked: Vec<PartRef>,
    pub plane: Option<u32>,
    pub hot: Option<PartRef>,
    pub playing: bool,
    pub show_planes: bool,
    pub speed: f64,
    /// Where in its round it is, while it stands still.
    pub time: f64,
    /// How long one round takes. Zero if nothing moves.
    pub end: f64,
    pub repeats: bool,
    pub blocked: Option<Blocked>,
    pub loose: Vec<u32>,
    pub apart: Vec<Mesh>,
    /// Turns per minute of each link, and speed of each joint in mm per second.
    pub rpm: Vec<f64>,
    pub pace: Vec<f64>,
    pub hits: Vec<TouchRow>,
    /// All the room it takes up while it runs.
    pub area: Option<[DVec2; 2]>,
    /// Links with a bar of their own, not only a gear.
    pub bars: Vec<u32>,
    pub working: bool,
    pub problem: Option<String>,
    pub revision: u64,
    pub tick: u64,
    pub fits: u64,
    /// What there is to print, and to buy.
    pub rows: Vec<parts::Row>,
    pub notes: Vec<Note>,
    pub screws: Vec<Screw>,
    /// The pieces are not ready yet.
    pub building: bool,
    pub failed: Option<String>,
    pub others: Vec<(StepId, String)>,
}

/// Where everything is right now. The interface asks for this while it runs.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Now {
    pub time: f64,
    pub joints: Vec<[f64; 2]>,
    pub angles: Vec<f64>,
    pub touching: Vec<PartRef>,
}

/// The way of one joint through a whole round.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Track {
    pub joint: u32,
    pub points: Vec<[f64; 2]>,
}

/// What is too large or too quick for the state.
#[derive(Clone, Default)]
pub struct Bench(Arc<Mutex<(Now, Arc<Vec<Track>>)>>);

impl Bench {
    pub fn now(&self) -> Now {
        self.0.lock().unwrap().0.clone()
    }
    pub fn tracks(&self) -> Arc<Vec<Track>> {
        self.0.lock().unwrap().1.clone()
    }
}
impl PartialEq for Bench {
    fn eq(&self, o: &Self) -> bool {
        Arc::ptr_eq(&self.0, &o.0)
    }
}
impl std::fmt::Debug for Bench {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Bench")
    }
}

const HOT: Rgba = [255, 196, 140, 255];

impl Engine {
    fn mechanism(&self) -> Option<(StepId, &Mechanism)> {
        let step = self.moving.as_ref()?.step?;
        match &self.design.step(step)?.op {
            Op::Mechanism { mechanism } => Some((step, mechanism)),
            _ => None,
        }
    }

    pub(super) fn open_mechanism(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|step| !self.design.active().iter().any(|s| s.id == step && s.alive())) {
            self.state.warning = Some("This mechanism is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let camera = self.moving.as_ref().map_or(self.camera, |s| s.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.moving = Some(Moving {
            step,
            picked: vec![],
            plane: None,
            hot: None,
            hot_plane: None,
            hot_arrow: false,
            playing: false,
            resume: false,
            speed: 1.0,
            time: 0.0,
            clock: Instant::now(),
            seen: Mechanism::default(),
            asked: 0,
            motion: Default::default(),
            fresh: false,
            models: Default::default(),
            pieces: Default::default(),
            parts: Default::default(),
            rows: vec![],
            failed: None,
            built: false,
            area: None,
            pulled: None,
            grip: None,
            show_planes: true,
            camera,
            follow: true,
            drags: u64::MAX / 2,
            tick: 0,
            fits: 0,
        });
        self.selection = self.bodies_of(step);
        self.check_mechanism();
    }

    pub(super) fn close_mechanism(&mut self) {
        if let Some(m) = self.moving.take() {
            self.camera = m.camera;
            self.drag = None;
            // All pieces, so that they can be moved together.
            self.selection = self.bodies_of(m.step);
        }
    }

    fn bodies_of(&self, step: Option<StepId>) -> Vec<BodyId> {
        let Some(s) = step.and_then(|s| self.design.step(s)) else { return vec![] };
        (0..s.outs.len()).filter(|i| !s.outs[*i].removed).map(|i| BodyId(s.id, i as u8)).collect()
    }

    pub(super) fn pieces_made(&mut self, id: u64, parts: Arc<Parts>, failed: Option<String>) {
        let Some(m) = self.moving.as_mut().filter(|m| m.asked == id) else { return };
        let mut models = Vec::new();
        for b in &parts.built {
            // Corners apart, so that edges look crisp.
            let Ok(p) = ekcad_core::geom::Part::mesh(b.mesh.clone(), None) else { continue };
            models.push((b.piece, self.gpu.model(&p.vertices, p.tris.as_flattened())));
        }
        m.pieces = Rc::new(models);
        m.rows = parts.list(&m.seen);
        (m.parts, m.failed, m.built) = (parts, failed, true);
    }

    /// After any change: drops what is gone and works out the new motion.
    pub(super) fn check_mechanism(&mut self) {
        let Some(m) = &self.moving else { return };
        let there = m.step.is_none_or(|step| self.design.active().iter().any(|s| s.id == step && s.alive()));
        let now = self.mechanism().filter(|_| there).map(|m| m.1.clone()).unwrap_or_default();
        let Some(m) = &mut self.moving else { return };
        if !there {
            (m.step, m.playing, m.time) = (None, false, 0.0);
        }
        if now == m.seen && m.asked != 0 {
            return;
        }
        m.picked.retain(|p| match *p {
            PartRef::Link(id) => now.link(id).is_some(),
            PartRef::Gear(id) => now.gear(id).is_some(),
            PartRef::Pin(id) => now.joint(id).is_some(),
        });
        m.plane = m.plane.filter(|p| now.planes.iter().any(|l| l.id == *p));
        m.hot = None;
        self.asks += 1;
        m.asked = self.asks;
        m.fresh = false;
        m.pulled = None;
        m.tick += 1;
        self.mover.ask(m.asked, &now);
        let looks = now.looks().into_iter().chain(now.base());
        let models = looks.filter(|l| !l.indices.is_empty()).map(|l| {
            let model = self.gpu.model(&l.vertices, &l.indices);
            (l.part, l, model)
        });
        m.models = Rc::new(models.collect());
        // The old pieces will do for a moment if everything is where it was.
        let same = now.joints.len() == m.seen.joints.len()
            && now.joints.iter().zip(&m.seen.joints).all(|(a, b)| a.id == b.id && a.at == b.at)
            && now.pieces() == m.seen.pieces();
        if !same {
            m.pieces = Default::default();
        }
        m.built = false;
        m.seen = now;
        self.write_now();
    }

    pub(super) fn moved(&mut self, id: u64, motion: Arc<Motion>) {
        let Some(m) = self.moving.as_mut().filter(|m| m.asked == id) else { return };
        let all = motion.poses.iter().flat_map(|p| &p.joints).copied();
        let room = m.seen.gears.iter().filter(|g| g.kind != GearKind::Rack).map(|g| m.seen.radius(g)).fold(m.seen.settings.bar, f64::max);
        let own = m.seen.bounds();
        m.area = all.map(|p| [p, p]).chain(own).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
        // Wheels that travel take up room around their middle.
        if let (Some(a), true) = (&mut m.area, m.seen.gears.iter().any(|g| m.seen.center(g).and_then(|c| m.seen.joint(c)).is_some_and(|j| !j.fixed))) {
            *a = [a[0] - room * 0.5, a[1] + room * 0.5];
        }
        let tracks = m.seen.joints.iter().enumerate().filter(|(_, j)| j.trace);
        let tracks = tracks.map(|(i, j)| Track { joint: j.id, points: motion.path(i).iter().map(|p| p.to_array()).collect() }).collect();
        self.bench.0.lock().unwrap().1 = Arc::new(tracks);
        m.motion = motion;
        m.fresh = true;
        m.tick += 1;
        if m.motion.end() == 0.0 {
            (m.playing, m.time) = (false, 0.0);
        }
        self.write_now();
        if self.moving.as_ref().is_some_and(|m| m.follow) && self.drag.is_none() {
            self.fit_mechanism();
        }
    }

    pub(super) fn fit_mechanism(&mut self) {
        let Some(place) = self.mech_place() else { return };
        let Some(m) = &self.moving else { return };
        let Some([a, b]) = m.area else { return };
        let top = m.seen.heights().last().map_or(0.0, |h| h.1);
        let corners = Aabb { min: a.extend(-m.seen.settings.base).as_vec3(), max: b.extend(top).as_vec3() };
        let c = ekcad_core::eval::corners(&corners).map(|p| place.point(p.as_dvec3()).as_vec3());
        self.fit_box(Aabb::of(c));
    }

    /// Whether it is running and needs a new picture all the time.
    pub(super) fn is_playing(&self) -> bool {
        self.moving.as_ref().is_some_and(|m| m.playing)
    }

    /// Lets time pass.
    pub(super) fn tick(&mut self) {
        let Some(m) = self.moving.as_mut().filter(|m| m.playing) else { return };
        let now = Instant::now();
        // After a hiccup it goes on from where it was.
        m.time += (now - m.clock).as_secs_f64().min(0.1) * m.speed;
        m.clock = now;
        self.write_now();
    }

    /// Where everything is at this moment.
    fn mech_pose(&self) -> Pose {
        let Some(m) = &self.moving else { return Pose::default() };
        if let Some(p) = &m.pulled {
            return p.clone();
        }
        let fits = m.motion.poses.first().is_some_and(|p| p.joints.len() == m.seen.joints.len() && p.angles.len() == m.seen.links.len());
        if fits && (m.fresh || m.playing) && (m.time != 0.0 || m.playing) {
            return m.motion.pose(m.time);
        }
        Pose { joints: m.seen.joints.iter().map(|j| j.at).collect(), angles: vec![0.0; m.seen.links.len()] }
    }

    fn write_now(&mut self) {
        let pose = self.mech_pose();
        let Some(m) = &self.moving else { return };
        let touching = if m.fresh && m.pulled.is_none() { m.motion.touching(m.time).into_iter().collect() } else { vec![] };
        self.bench.0.lock().unwrap().0 = Now {
            time: m.motion.fold(m.time),
            joints: pose.joints.iter().map(|p| p.to_array()).collect(),
            angles: pose.angles,
            touching,
        };
    }

    /// Every edit to the mechanism. The first one makes the step. Edits that
    /// `move` something first make the present position the starting one, so
    /// that things change where they are seen.
    fn edit_mechanism(&mut self, gesture: u64, moves: bool, edit: impl FnOnce(&mut Mechanism) -> Result<(), String>) -> bool {
        self.state.notice = None;
        let Some(open) = &self.moving else { return false };
        let (at, place) = (open.step, self.plane);
        let mut new = self.mechanism().map(|m| m.1.clone()).unwrap_or_default();
        let here = moves && (open.time != 0.0 || open.pulled.is_some());
        if here {
            let t = open.motion.fold(open.time);
            adopt(&mut new, &self.mech_pose());
            for d in &mut new.drives {
                d.phase = (d.phase + d.rpm * 6.0 * t).rem_euclid(360.0);
            }
        }
        if let Err(e) = edit(&mut new).and_then(|()| new.check()) {
            self.state.warning = Some(e);
            return false;
        }
        new.tidy();
        // The new start is where it is now.
        if here && let Some(m) = &mut self.moving {
            m.time = 0.0;
        }
        let made = std::cell::Cell::new(at);
        let put = |d: &mut Design, s: &mut Vec<BodyId>| {
            let step = at.unwrap_or_else(|| {
                d.add(Op::Mechanism { mechanism: Mechanism::default() }, vec![Out { place, ..Default::default() }])
            });
            let Some(step) = d.step_mut(step) else { return };
            if let Op::Mechanism { mechanism } = &mut step.op {
                *mechanism = new;
            }
            made.set(Some(step.id));
            *s = vec![];
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design, &mut self.selection);
            self.state.warning = None;
            self.touch();
        } else {
            let before = self.rev;
            self.change(put);
            if self.rev == before {
                return true;
            }
        }
        self.gesture = (gesture, self.rev);
        let step = made.get();
        self.selection = self.bodies_of(step);
        if let Some(m) = self.moving.as_mut().filter(|m| m.step != step) {
            m.step = step;
            self.check_mechanism();
        }
        true
    }

    fn pick_parts(&mut self, parts: Vec<PartRef>) {
        if let Some(m) = &mut self.moving {
            (m.picked, m.plane) = (parts, None);
        }
    }

    pub(super) fn mech_with(&mut self, action: MechEdit, gesture: u64) {
        use MechEdit as E;
        if let E::Open { step } = action {
            let same = self.moving.as_ref().is_some_and(|m| m.step == step);
            return if same { () } else { self.open_mechanism(step) };
        }
        if self.moving.is_none() {
            return;
        }
        if let Some(m) = &mut self.moving {
            match action {
                E::Insert { .. } | E::AddTrain { .. } => (m.follow, m.fits) = (true, m.fits + 1),
                // What is drawn by hand stays where the pointer put it.
                E::AddBar { .. } | E::AddGear { .. } | E::AddJoint { .. } | E::Place { .. } => m.follow = false,
                _ => {}
            }
        }
        let mut made: Vec<PartRef> = vec![];
        let out = &mut made;
        let mut picks = true;
        match action {
            E::Open { .. } => {}
            E::Close => return self.close_mechanism(),
            E::Insert { template } => {
                let area = self.moving.as_ref().and_then(|m| m.area).filter(|_| self.mechanism().is_some_and(|m| !m.1.joints.is_empty()));
                self.edit_mechanism(gesture, true, |m| {
                    let new = template.build()?;
                    // Beside what is there already.
                    let motion = run_all(&new, &|| false);
                    let left = motion.poses.iter().flat_map(|p| &p.joints).map(|p| p.x).chain(new.bounds().map(|b| b[0].x)).fold(f64::MAX, f64::min);
                    m.insert(&new, area.map_or(DVec2::ZERO, |a| DVec2::new((a[1].x + 20.0 - left).round(), 0.0)));
                    Ok(())
                });
            }
            E::AddTrain { stages } => {
                if stages.is_empty() || stages.len() > 6 {
                    return;
                }
                let area = self.moving.as_ref().and_then(|m| m.area).filter(|_| self.mechanism().is_some_and(|m| !m.1.joints.is_empty()));
                self.edit_mechanism(gesture, true, |m| {
                    let room = m.settings.module * stages[0][0] as f64 / 2.0 + 20.0;
                    m.add_train(area.map_or(DVec2::ZERO, |a| DVec2::new((a[1].x + room).round(), 0.0)), &stages);
                    Ok(())
                });
            }
            E::AddBar { ends } => {
                self.edit_mechanism(gesture, true, |m| {
                    let joints = ends.into_iter().map(|e| m.end(e, false)).collect();
                    out.push(PartRef::Link(m.add_bar(joints)?));
                    Ok(())
                });
            }
            E::AddGear { at, teeth, kind, snap } => {
                self.edit_mechanism(gesture, true, |m| {
                    let new = !matches!(at, End::Joint(_));
                    let center = m.end(at, true);
                    if kind == GearKind::Rack {
                        return Err("A rack goes with a gear. Select one first.".into());
                    }
                    // A bar that turns around the same fixed pivot stays separate until it is fastened.
                    out.push(PartRef::Gear(m.add_gear(center, teeth, kind, None)));
                    if new {
                        let at = m.joint(center).unwrap().at;
                        m.place(&[(center, at)], snap);
                    }
                    Ok(())
                });
            }
            E::AddRack { gear, teeth } => {
                self.edit_mechanism(gesture, true, |m| {
                    out.push(PartRef::Gear(m.add_rack(gear, teeth)?));
                    Ok(())
                });
            }
            E::AddJoint { at, fixed } => {
                self.edit_mechanism(gesture, true, |m| {
                    out.push(PartRef::Pin(m.end(at, fixed)));
                    Ok(())
                });
            }
            E::Place { joints, snap } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    m.place(&joints, snap);
                    Ok(())
                });
            }
            E::Grab => {
                let Some(m) = &mut self.moving else { return };
                (m.resume, m.playing, m.grip) = (m.playing, false, None);
                m.time = m.motion.fold(m.time);
                m.tick += 1;
                self.write_now();
                return;
            }
            E::Pull { hold, to } => {
                let pose = self.mech_pose();
                let Some(m) = &mut self.moving else { return };
                let grip = match (m.grip, hold) {
                    (Some(g), _) => g,
                    (None, Hold::Joint(id)) => Grip::Joint(id),
                    (None, Hold::Link(id, at)) => {
                        // Back to where that spot is in the starting position.
                        let Some(l) = m.seen.links.iter().position(|l| l.id == id) else { return };
                        let Some(c) = m.seen.joints.iter().position(|j| j.id == m.seen.links[l].joints[0]) else { return };
                        Grip::Link(id, m.seen.joints[c].at + DVec2::from_angle(-pose.angles[l]).rotate(at - pose.joints[c]))
                    }
                };
                m.grip = Some(grip);
                m.pulled = Some(pull(&m.seen, &pose, grip, to));
                m.tick += 1;
                self.write_now();
                return;
            }
            E::Release => {
                if self.moving.as_ref().is_some_and(|m| m.pulled.is_some()) {
                    self.edit_mechanism(0, true, |_| Ok(()));
                }
                let Some(m) = &mut self.moving else { return };
                (m.pulled, m.grip) = (None, None);
                (m.playing, m.resume, m.clock) = (m.resume, false, Instant::now());
                m.tick += 1;
                self.write_now();
                return;
            }
            E::SetJoint { joint } => {
                picks = false;
                // Its place, slot and hold are part of the shape. Name and trace are not.
                let old = self.mechanism().and_then(|m| m.1.joint(joint.id)).cloned();
                let Some(old) = old else { return };
                let shapes = old.fixed != joint.fixed || old.rail != joint.rail || old.at != joint.at;
                self.edit_mechanism(gesture, shapes, |m| {
                    let Some(j) = m.joint_mut(joint.id) else { return Ok(()) };
                    let at = j.at;
                    *j = joint.clone();
                    j.at = at;
                    if j.fixed {
                        j.rail = None;
                    }
                    if old.at != joint.at {
                        m.place(&[(joint.id, joint.at)], 1e-6);
                    }
                    Ok(())
                });
            }
            E::SetLink { link } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    if let Some(l) = m.link_mut(link.id) {
                        (l.name, l.color, l.locked, l.plane) = (link.name, link.color, link.locked, link.plane);
                    }
                    Ok(())
                });
            }
            E::SetGear { gear } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    let Some(g) = m.gears.iter_mut().find(|g| g.id == gear.id) else { return Ok(()) };
                    let sized = g.teeth != gear.teeth || g.kind != gear.kind;
                    // Racks stay racks: they need a line instead of a middle.
                    if g.kind != GearKind::Rack && gear.kind != GearKind::Rack {
                        g.kind = gear.kind;
                    }
                    (g.name, g.color, g.teeth) = (gear.name, gear.color, gear.teeth.clamp(FEWEST_TEETH, MOST_TEETH));
                    if g.plane != gear.plane {
                        m.set_gear_plane(gear.id, gear.plane);
                    }
                    if sized {
                        m.meshes = m.meshes.iter().copied().filter(|t| m.gear(t.0).zip(m.gear(t.1)).is_some_and(|(a, b)| m.reach(a, b).is_some())).collect();
                        m.settle(Some(gear.id));
                    }
                    Ok(())
                });
            }
            E::SetLength { link, length } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    if !(0.1..=5000.0).contains(&length) {
                        return Err("A bar is between 0.1 and 5000 mm long.".into());
                    }
                    m.set_length(link, length);
                    Ok(())
                });
            }
            E::Mesh { a, b, on } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    if !on {
                        m.meshes.retain(|t| *t != Mesh(a, b) && *t != Mesh(b, a));
                        return Ok(());
                    }
                    let (Some(x), Some(y)) = (m.gear(a), m.gear(b)) else { return Ok(()) };
                    if x.link == y.link || m.reach(x, y).is_none() {
                        return Err("These two gears cannot drive each other.".into());
                    }
                    m.mesh(a, b);
                    m.settle(Some(b));
                    Ok(())
                });
            }
            E::Fasten { a, b } => _ = self.edit_mechanism(gesture, true, |m| m.fasten(a, b)),
            E::Weld { from, to } => {
                self.edit_mechanism(gesture, true, |m| {
                    m.weld(from, to)?;
                    out.push(PartRef::Pin(to));
                    Ok(())
                });
            }
            E::Remove { parts } => {
                let ids = |f: fn(&PartRef) -> Option<u32>| parts.iter().filter_map(f).collect::<Vec<u32>>();
                let joints = ids(|p| if let PartRef::Pin(i) = p { Some(*i) } else { None });
                let links = ids(|p| if let PartRef::Link(i) = p { Some(*i) } else { None });
                let gears = ids(|p| if let PartRef::Gear(i) = p { Some(*i) } else { None });
                self.edit_mechanism(gesture, true, |m| {
                    m.remove(&joints, &links, &gears);
                    Ok(())
                });
            }
            E::Duplicate { parts } => {
                let ids = |f: fn(&PartRef) -> Option<u32>| parts.iter().filter_map(f).collect::<Vec<u32>>();
                let joints = ids(|p| if let PartRef::Pin(i) = p { Some(*i) } else { None });
                let links = ids(|p| if let PartRef::Link(i) = p { Some(*i) } else { None });
                let gears = ids(|p| if let PartRef::Gear(i) = p { Some(*i) } else { None });
                self.edit_mechanism(gesture, true, |m| {
                    let new = m.duplicate(&joints, &links, &gears, DVec2::new(10.0, -10.0));
                    let made = |l: &&ekcad_core::mechanism::Link| l.joints.iter().any(|j| new.contains(j));
                    out.extend(m.links.iter().filter(made).map(|l| m.gears.iter().find(|g| g.link == l.id).map_or(PartRef::Link(l.id), |g| PartRef::Gear(g.id))));
                    if out.is_empty() {
                        out.extend(new.into_iter().map(PartRef::Pin));
                    }
                    Ok(())
                });
            }
            E::AddDrive { on } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| m.add_drive(on).map(|_| ()));
            }
            E::SetDrive { drive } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    m.drives.iter_mut().filter(|d| d.id == drive.id).for_each(|d| *d = Drive { on: d.on, ..drive.clone() });
                    Ok(())
                });
            }
            E::RemoveDrive { drive } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    m.drives.retain(|d| d.id != drive);
                    Ok(())
                });
            }
            E::AddPlane => {
                let mut id = 0;
                self.edit_mechanism(gesture, false, |m| {
                    id = m.add_plane();
                    Ok(())
                });
                self.pick_parts(vec![]);
                if let Some(m) = &mut self.moving {
                    m.plane = Some(id);
                }
                return;
            }
            E::SetPlane { plane } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    m.planes.iter_mut().filter(|p| p.id == plane.id).for_each(|p| *p = plane.clone());
                    Ok(())
                });
            }
            E::MovePlane { plane, to } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    let from = m.level(plane);
                    let p = m.planes.remove(from);
                    m.planes.insert(to.min(m.planes.len()), p);
                    Ok(())
                });
            }
            E::RemovePlane { plane } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    m.remove_plane(plane);
                    Ok(())
                });
            }
            E::Assign { parts, plane } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    for p in parts {
                        match p {
                            PartRef::Link(id) => m.link_mut(id).into_iter().for_each(|l| l.plane = plane),
                            PartRef::Gear(id) => m.set_gear_plane(id, plane),
                            PartRef::Pin(_) => {}
                        }
                    }
                    Ok(())
                });
            }
            E::Arrange => {
                picks = false;
                let mut left = 0;
                let ok = self.edit_mechanism(gesture, false, |m| {
                    left = arrange(m);
                    Ok(())
                });
                let count = self.mechanism().map_or(0, |m| m.1.planes.len());
                if ok {
                    self.state.notice = Some(match left {
                        0 => format!("Nothing touches on {count} {}.", if count == 1 { "plane" } else { "planes" }),
                        n => format!("This is the best order found, but {n} {} still touch. Move pivots further apart, or change lengths.", if n == 1 { "pair of parts" } else { "pairs of parts" }),
                    });
                }
            }
            E::Settings { settings } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    let sized = m.settings.module != settings.module || m.settings.bar != settings.bar;
                    m.settings = settings;
                    if sized && settings.module > 0.0 {
                        m.settle(None);
                    }
                    Ok(())
                });
            }
            E::Own { parts, field, value } => {
                picks = false;
                let moves = field.as_deref().is_none_or(|f| f == "module" || f == "width");
                self.edit_mechanism(gesture, moves, |m| {
                    let mut teeth = vec![];
                    let mut wide = false;
                    for p in parts {
                        let own = match p {
                            PartRef::Link(id) => m.link_mut(id).map(|l| &mut l.own),
                            PartRef::Gear(id) => m.gears.iter_mut().find(|g| g.id == id).map(|g| &mut g.own),
                            PartRef::Pin(id) => m.joint_mut(id).map(|j| &mut j.own),
                        };
                        let Some(own) = own else { continue };
                        let before = *own;
                        match &field {
                            None => *own = Own::default(),
                            Some(f) => {
                                let mut all = serde_json::to_value(*own).map_err(|e| e.to_string())?;
                                all[f.as_str()] = value.clone();
                                *own = serde_json::from_value(all).map_err(|_| "This value cannot be used here.".to_string())?;
                            }
                        }
                        wide |= before.width != own.width;
                        if let PartRef::Gear(id) = p {
                            teeth.push((id, before.module != own.module));
                        }
                    }
                    for (id, sized) in teeth {
                        m.share_teeth(id, id);
                        if sized {
                            m.settle(Some(id));
                        }
                    }
                    // Racks lie further from their gear when they are wider.
                    if wide && m.gears.iter().any(|g| g.kind == GearKind::Rack) {
                        m.settle(None);
                    }
                    Ok(())
                });
            }
            E::Bore { link, bore } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    m.link_mut(link).into_iter().for_each(|l| l.bore = bore);
                    Ok(())
                });
            }
            E::Flat { on } => {
                picks = false;
                self.edit_mechanism(gesture, false, |m| {
                    m.flat = on;
                    Ok(())
                });
            }
            E::Scale { by } => {
                picks = false;
                self.edit_mechanism(gesture, true, |m| {
                    if !(0.01..=100.0).contains(&by) {
                        return Err("The scale must be between 1% and 10,000%.".into());
                    }
                    m.scale(by);
                    Ok(())
                });
            }
            E::Pick { parts, plane, extend } => {
                let Some(m) = &mut self.moving else { return };
                if !extend {
                    m.picked.clear();
                }
                for p in parts {
                    match m.picked.iter().position(|q| *q == p) {
                        Some(i) if extend => _ = m.picked.remove(i),
                        Some(_) => {}
                        None => m.picked.push(p),
                    }
                }
                m.plane = plane;
                return;
            }
            E::ShowPlanes { on } => {
                self.moving.iter_mut().for_each(|m| m.show_planes = on);
                return;
            }
            E::Play { on } => {
                let Some(m) = &mut self.moving else { return };
                m.playing = on && m.motion.end() > 0.0;
                m.clock = Instant::now();
                m.time = m.motion.fold(m.time);
                m.tick += 1;
                self.write_now();
                return;
            }
            E::Speed { speed } => {
                self.moving.iter_mut().for_each(|m| m.speed = speed.clamp(0.05, 20.0));
                return;
            }
            E::Seek { time } => {
                let Some(m) = &mut self.moving else { return };
                let end = m.motion.end();
                (m.playing, m.time) = (false, if m.motion.repeats { time.rem_euclid(end.max(1e-9)) } else { time.clamp(0.0, end) });
                m.tick += 1;
                self.write_now();
                return;
            }
        }
        if picks && !made.is_empty() {
            self.pick_parts(made);
        }
    }

    // ---- The 3D view ----

    fn mech_place(&self) -> Option<Placement> {
        let m = self.moving.as_ref()?;
        let own = m.step.and_then(|s| self.design.step(s)).and_then(|s| s.outs.iter().find(|o| !o.removed).or(s.outs.first())).map_or(self.plane, |o| o.place);
        Some(own.then(&Placement::at(DVec3::Z * m.seen.settings.base)))
    }

    /// Where a part is, given where its body starts.
    fn part_place(m: &Moving, pose: &Pose, part: PartRef) -> Placement {
        let joint = |id: u32| m.seen.joints.iter().position(|j| j.id == id).map_or(DVec2::ZERO, |i| pose.joints[i]);
        let link = |id: u32| {
            let i = m.seen.links.iter().position(|l| l.id == id);
            i.map_or(Placement::default(), |i| Placement {
                pos: joint(m.seen.links[i].joints[0]).extend(0.0),
                rot: DQuat::from_rotation_z(pose.angles[i]),
                scale: 1.0,
            })
        };
        match part {
            PartRef::Pin(id) => Placement::at(joint(id).extend(0.0)),
            PartRef::Link(id) => link(id),
            PartRef::Gear(id) => m.seen.gear(id).map_or(Placement::default(), |g| link(g.link)),
        }
    }

    fn slab(m: &Moving, plane: u32) -> Option<Aabb> {
        let [a, b] = m.area?;
        let (low, high) = m.seen.heights()[m.seen.planes.iter().position(|p| p.id == plane)?];
        let room = DVec2::splat(m.seen.settings.bar * 1.5 + 4.0);
        Some(Aabb { min: (a - room).extend(low).as_vec3(), max: (b + room).extend(high).as_vec3() })
    }

    /// The part or else the planes under the pointer, and where they were hit.
    /// The picked plane comes first, so that it can be dragged through others.
    fn mech_at(&self, at: Vec2) -> (Option<PartRef>, Vec<(u32, DVec3)>) {
        let (Some(m), Some(place)) = (&self.moving, self.mech_place()) else { return (None, vec![]) };
        let pose = self.mech_pose();
        let (eye, ray) = self.ray(at);
        let mut best: Option<(f32, PartRef)> = None;
        for (part, look, _) in m.models.iter().filter(|p| p.0 != PartRef::Pin(0)) {
            let back = place.then(&Self::part_place(m, &pose, *part)).inverse();
            let (o, d) = (back.point(eye).as_vec3(), (back.rot * ray).as_vec3() * back.scale as f32);
            for t in look.indices.chunks(3) {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| look.vertices[i as usize].position);
                if let Some((t, ..)) = ekcad_core::mesh::ray_triangle(o, d, a, b, c)
                    && best.is_none_or(|b| t < b.0)
                {
                    best = Some((t, *part));
                }
            }
        }
        if best.is_some() || !m.show_planes {
            return (best.map(|b| b.1), vec![]);
        }
        let back = place.inverse();
        let (o, d) = (back.point(eye).as_vec3(), (back.rot * ray).as_vec3());
        let mut planes: Vec<(f32, u32)> =
            m.seen.planes.iter().filter_map(|p| Some((Self::slab(m, p.id)?.ray(o, d.recip())?, p.id))).collect();
        planes.sort_by(|a, b| (m.plane != Some(a.1)).cmp(&(m.plane != Some(b.1))).then(a.0.total_cmp(&b.0)));
        (None, planes.into_iter().map(|(t, id)| (id, place.point((o + d * t).as_dvec3()))).collect())
    }

    /// The thickness arrow of the picked plane: its foot, direction and length.
    fn level_arrow(&self) -> Option<(DVec3, DVec3, f64)> {
        let m = self.moving.as_ref().filter(|m| m.show_planes)?;
        let b = Self::slab(m, m.plane?)?;
        let place = self.mech_place()?;
        let foot = DVec3::new(b.max.x as f64, b.min.y as f64, b.min.z as f64);
        Some((place.point(foot), place.rot * DVec3::Z, (b.max.z - b.min.z) as f64 * place.scale))
    }

    pub(super) fn hover_mechanism(&mut self, at: Vec2) {
        let size = self.view_size();
        let arrow = self.level_arrow().is_some_and(|(foot, up, length)| {
            let mm = self.camera.mm_per_point(foot.as_vec3(), size) as f64;
            (0..9).any(|i| {
                let p = foot + up * (length + (2.0 + i as f64 * 4.0) * mm);
                self.camera.project(p.as_vec3(), size).is_some_and(|q| q.distance(at) < 9.0)
            })
        });
        // While it runs, what is under the pointer changes all the time.
        let (hot, plane) = if arrow || self.is_playing() { (None, vec![]) } else { self.mech_at(at) };
        if let Some(m) = &mut self.moving {
            (m.hot, m.hot_plane, m.hot_arrow) = (hot, plane.first().map(|p| p.0), arrow);
        }
    }

    pub(super) fn menu_mechanism(&mut self, at: Vec2) {
        let (part, planes) = self.mech_at(at);
        let plane = planes.first().map(|p| p.0);
        let Some(m) = &self.moving else { return };
        if part.map_or(m.plane.is_none() || m.plane != plane, |p| !m.picked.contains(&p)) {
            self.mech_with(MechEdit::Pick { parts: part.into_iter().collect(), plane, extend: false }, 0);
        }
    }

    pub(super) fn press_mechanism(&mut self, at: Vec2, shift: bool) -> Option<Drag> {
        let m = self.moving.as_mut()?;
        m.drags += 1;
        let (gesture, plane) = (m.drags, m.plane);
        if m.hot_arrow {
            let (foot, up, length) = self.level_arrow()?;
            return Some(Drag::Thick { plane: plane?, foot, up, shift: length - self.along_arrow(foot, up, at)?, start: at, gesture });
        }
        let (part, slab) = self.mech_at(at);
        if let Some(p) = part {
            self.mech_with(MechEdit::Pick { parts: vec![p], plane: None, extend: shift }, 0);
            return Some(Drag::Orbit { click: false });
        }
        let Some((id, spot)) = slab.first().copied() else { return Some(Drag::Orbit { click: !shift }) };
        // A plane that is picked can be dragged above or below others.
        if plane == Some(id) {
            let up = self.mech_place()?.rot * DVec3::Z;
            let from = self.along_arrow(spot, up, at)?;
            return Some(Drag::Order { plane: id, foot: spot, up, from, start: at, gesture });
        }
        self.mech_with(MechEdit::Pick { parts: vec![], plane: Some(id), extend: false }, 0);
        Some(Drag::Orbit { click: false })
    }

    /// A click on the picked plane goes through to the next one behind it.
    pub(super) fn pick_next_plane(&mut self, at: Vec2, plane: u32) {
        let (_, all) = self.mech_at(at);
        if let Some(next) = all.iter().map(|p| p.0).find(|p| *p != plane) {
            self.mech_with(MechEdit::Pick { parts: vec![], plane: Some(next), extend: false }, 0);
        }
    }

    pub(super) fn drag_thickness(&mut self, plane: u32, foot: DVec3, up: DVec3, shift: f64, at: Vec2, gesture: u64) {
        let (Some(now), Some(place)) = (self.along_arrow(foot, up, at), self.mech_place()) else { return };
        let mm = ((now + shift) / place.scale / 0.2).round() * 0.2;
        let mm = (mm.clamp(0.4, 100.0) * 1000.0).round() / 1000.0;
        let level = self.mechanism().and_then(|m| m.1.planes.iter().find(|p| p.id == plane)).cloned();
        if let Some(l) = level {
            self.mech_with(MechEdit::SetPlane { plane: Level { thickness: mm, ..l } }, gesture);
        }
    }

    /// Moves a plane past its neighbour once it is dragged over the middle of that.
    pub(super) fn drag_order(&mut self, plane: u32, foot: DVec3, up: DVec3, from: f64, at: Vec2, gesture: u64) {
        let (Some(now), Some(place), Some((_, m))) = (self.along_arrow(foot, up, at), self.mech_place(), self.mechanism()) else { return };
        let z = place.inverse().point(foot + up * (now - from)).z;
        let heights = m.heights();
        let i = m.level(plane);
        let mid = |k: usize| (heights[k].0 + heights[k].1) / 2.0;
        let to = if i + 1 < heights.len() && z > mid(i + 1) {
            i + 1
        } else if i > 0 && z < mid(i - 1) {
            i - 1
        } else {
            return;
        };
        self.mech_with(MechEdit::MovePlane { plane, to }, gesture);
    }

    pub(super) fn draw_mechanism<'a>(&self, models: &'a [(PartRef, Look, Model)], pieces: &'a [(Piece, Model)], f: &mut Frame<'a>) {
        let (Some(m), Some(place)) = (&self.moving, self.mech_place()) else { return };
        let pose = self.mech_pose();
        let touching = if m.fresh && m.pulled.is_none() { m.motion.touching(m.time) } else { HashSet::new() };
        for (piece, model) in pieces {
            let own = match *piece {
                Piece::Base => Placement::default(),
                Piece::Link(id) => Self::part_place(m, &pose, PartRef::Link(id)),
                Piece::Pin(j) | Piece::Cap(j) | Piece::Spacer(j, _) => Self::part_place(m, &pose, PartRef::Pin(j)),
            };
            let mut style = Style { model: glam::Mat4::from(place.then(&own).matrix().as_affine3()), ..Default::default() };
            let members = m.seen.members(*piece);
            if members.iter().any(|p| touching.contains(p)) {
                style.tint = Vec4::new(1.0, 0.08, 0.1, 0.85);
            } else if members.iter().any(|p| m.picked.contains(p)) {
                style.tint = Vec4::new(1.0, 0.59, 0.24, 0.45);
            } else if m.hot.is_some_and(|h| members.contains(&h)) {
                style.tint = Vec4::new(1.0, 1.0, 1.0, 0.25);
            }
            f.solids.push((model, style));
        }
        for (part, _, model) in models.iter().filter(|_| pieces.is_empty()) {
            let at = if *part == PartRef::Pin(0) { place } else { place.then(&Self::part_place(m, &pose, *part)) };
            let mut style = Style { model: glam::Mat4::from(at.matrix().as_affine3()), ..Default::default() };
            if touching.contains(part) {
                style.tint = Vec4::new(1.0, 0.08, 0.1, 0.85);
            } else if m.picked.contains(part) {
                style.tint = Vec4::new(1.0, 0.59, 0.24, 0.45);
            } else if m.hot == Some(*part) {
                style.tint = Vec4::new(1.0, 1.0, 1.0, 0.25);
            }
            f.solids.push((model, style));
        }
        for t in self.bench.tracks().iter() {
            let z = m.seen.heights().last().map_or(0.0, |h| h.1) + 0.8;
            let at = |p: &[f64; 2]| place.point(DVec3::new(p[0], p[1], z)).as_vec3();
            t.points.windows(2).for_each(|w| line(&mut f.top_lines, at(&w[0]), at(&w[1]), [84, 142, 245, 255]));
        }
        if !m.show_planes {
            return;
        }
        let world = place.matrix();
        for p in &m.seen.planes {
            let Some(b) = Self::slab(m, p.id) else { continue };
            let picked = m.plane == Some(p.id);
            let hot = m.hot_plane == Some(p.id);
            let lines = if picked { &mut f.top_lines } else { &mut f.lines };
            handles::box_lines(lines, &b, &world, if picked { ORANGE } else if hot { HOT } else { [150, 160, 178, 150] });
            let alpha = if picked { 60 } else if hot { 40 } else { continue };
            let z = (b.min.z + b.max.z) / 2.0;
            let c = [(b.min.x, b.min.y), (b.max.x, b.min.y), (b.max.x, b.max.y), (b.min.x, b.max.y)];
            let c = c.map(|(x, y)| place.point(Vec3::new(x, y, z).as_dvec3()).as_vec3());
            for i in [0, 1, 2, 0, 2, 3] {
                f.sheets.push(GpuVertex { position: c[i], normal: Vec3::Z, color: [255, 170, 90, alpha] });
            }
        }
        if let Some((foot, up, length)) = self.level_arrow() {
            let color = if m.hot_arrow || matches!(self.drag, Some(Drag::Thick { .. })) { ORANGE } else { [84, 142, 245, 255] };
            let size = self.view_size();
            let base = foot + up * length;
            let mm = self.camera.mm_per_point(base.as_vec3(), size) as f64;
            let tip = base + up * 18.0 * mm;
            let mut ink = sketching::Ink { camera: &self.camera, size, plane: Placement::default(), out: &mut f.marks };
            ink.stroke(base.as_vec3(), tip.as_vec3(), 2.5, color);
            handles::cone(&mut f.top, tip.as_vec3(), up.as_vec3(), 6.0 * mm as f32, 14.0 * mm as f32, color);
        }
    }

    pub(super) fn mech_state(&self) -> Option<MechState> {
        let m = self.moving.as_ref()?;
        let motion = &m.motion;
        let others = self.design.active().iter().filter(|x| x.alive() && matches!(x.op, Op::Mechanism { .. }));
        let fits = |v: &Vec<f64>, n: usize| if v.len() == n { v.clone() } else { vec![0.0; n] };
        Some(MechState {
            step: m.step,
            mechanism: m.seen.clone(),
            picked: m.picked.clone(),
            plane: m.plane,
            hot: m.hot,
            playing: m.playing,
            show_planes: m.show_planes,
            speed: m.speed,
            time: if m.playing { 0.0 } else { motion.fold(m.time) },
            end: motion.end(),
            repeats: motion.repeats,
            blocked: motion.blocked.clone(),
            loose: motion.loose.clone(),
            apart: motion.apart.clone(),
            rpm: fits(&motion.rpm, m.seen.links.len()),
            pace: fits(&motion.speed, m.seen.joints.len()),
            hits: motion.hits.iter().map(|h| TouchRow { hit: h.clone(), names: [h.a, h.b].map(|p| m.seen.part_name(p)) }).collect(),
            bars: m.seen.links.iter().filter(|l| m.seen.has_bar(l)).map(|l| l.id).collect(),
            area: m.area,
            working: !m.fresh,
            problem: m.step.and_then(|s| self.shown.problems.get(&s).cloned()).filter(|_| !m.seen.links.is_empty()),
            revision: m.asked,
            tick: m.tick,
            fits: m.fits,
            rows: m.rows.clone(),
            notes: m.parts.notes.clone(),
            screws: m.parts.screws.clone(),
            building: !m.built,
            failed: m.failed.clone(),
            others: others.enumerate().map(|(i, x)| (x.id, format!("Mechanism {}", i + 1))).collect(),
        })
    }
}
