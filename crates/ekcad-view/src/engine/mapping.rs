//! The map that is open: which area is chosen, getting it from the servers,
//! and the settings of the model that is made of it.

use super::objects::ObjectEdit;
use super::*;
use crate::fetch::{Fetcher, Place, Servers};
use ekcad_core::design::{FileBytes, stamp};
use ekcad_core::land::{Area, Land, osm_file, things};
use ekcad_core::maps::{Facts, Map};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Larger files would take minutes, and much more than a model can show.
const LARGEST: u64 = 400_000_000;

pub(super) struct Mapping {
    /// The models that were open here, the newest last. Undo may take one away and bring it back.
    steps: Vec<StepId>,
    pub camera: Camera,
    pub follow: bool,
    area: Option<Area>,
    places: Vec<Place>,
    /// Nothing was found.
    nothing: bool,
    /// What is going on, and how to stop it.
    busy: Option<(u64, String, Arc<AtomicBool>)>,
    /// What came, until the design may change.
    ready: Option<Land>,
}
impl Drop for Mapping {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Mapping {
    fn stop(&mut self) {
        self.ready = None;
        if let Some((_, _, stop)) = self.busy.take() {
            stop.store(true, Relaxed);
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MapEdit {
    /// Without a step it starts a new map.
    Open { step: Option<StepId> },
    Close,
    /// The person knows which servers are asked.
    Agree,
    Search { text: String },
    /// The rectangle on the map.
    Area { area: Area },
    /// Asks the servers for what is in it.
    Get,
    Cancel,
    /// A file from openstreetmap.org.
    File { path: PathBuf },
    Style { action: ObjectEdit },
    Rename { name: String },
    /// Layers that were deleted come back.
    Restore,
    Servers { servers: Servers },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapState {
    pub step: Option<StepId>,
    pub name: String,
    pub style: Option<ObjectState>,
    pub facts: Arc<Facts>,
    pub removed: bool,
    /// The rectangle that is chosen, its sides in metres, and what is wrong with it.
    pub area: Option<Area>,
    pub size: [f64; 2],
    pub problem: Option<String>,
    /// The model is about another area than the rectangle.
    pub differs: bool,
    pub places: Vec<Place>,
    pub nothing: bool,
    pub busy: Option<String>,
    pub agreed: bool,
    pub servers: Servers,
}

/// What a thread found out, on its way to the engine.
pub enum Found {
    Busy(String),
    Places(Result<Vec<Place>, String>),
    Land(Result<Land, String>),
}
#[derive(Clone)]
pub struct Mapped(u64, Arc<std::sync::Mutex<Option<Found>>>);
impl std::fmt::Debug for Mapped {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Mapped")
    }
}

impl Engine {
    pub(super) fn map(&self) -> Option<(StepId, &Map)> {
        let steps = &self.mapping.as_ref()?.steps;
        let step = self.design.active().iter().filter(|s| s.alive()).rfind(|s| steps.contains(&s.id))?;
        if let Op::Map { map } = &step.op { Some((step.id, map)) } else { None }
    }
    pub(super) fn map_step(&self) -> Option<StepId> {
        self.map().map(|m| m.0)
    }
    pub(super) fn open_map(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        let area = match step {
            None => None,
            Some(step) => match self.design.active().iter().find(|s| s.id == step && s.alive()).map(|s| &s.op) {
                Some(Op::Map { map }) => Some(map.area),
                _ => {
                    self.state.warning = Some("This map is turned off, or comes after the point the timeline is rolled back to.".into());
                    return;
                }
            },
        };
        let camera = self.mapping.as_ref().map_or(self.camera, |m| m.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        let atlas = self.atlas.clone();
        std::thread::spawn(move || atlas.tidy());
        self.mapping = Some(Mapping { steps: step.into_iter().collect(), camera, follow: true, area, places: vec![], nothing: false, busy: None, ready: None });
        self.fit();
    }

    pub(super) fn close_map(&mut self) {
        let step = self.map_step();
        if let Some(m) = self.mapping.take() {
            self.camera = m.camera;
            self.drag = None;
            self.selection = self.shown.bodies.iter().map(|b| b.id).filter(|id| Some(id.0) == step).collect();
        }
    }

    pub(super) fn map_made(&mut self) {
        if self.mapping.as_ref().is_some_and(|m| m.follow) && self.map().is_some() && self.drag.is_none() {
            self.fit_again();
        }
    }

    /// Does something slow on a thread. Only the newest of them is listened to.
    fn seek(&mut self, says: &str, work: impl FnOnce(&Fetcher, &AtomicBool, &dyn Fn(&str)) -> Found + Send + 'static) {
        self.asks += 1;
        let (id, stop, atlas, myself) = (self.asks, Arc::new(AtomicBool::new(false)), self.atlas.clone(), self.myself.clone());
        let Some(m) = &mut self.mapping else { return };
        m.stop();
        m.busy = Some((id, says.into(), stop.clone()));
        std::thread::spawn(move || {
            let send = |f: Found| _ = myself.send(Command::Mapped(Mapped(id, Arc::new(std::sync::Mutex::new(Some(f))))));
            let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&atlas, &stop, &|t| send(Found::Busy(t.into())))));
            send(found.unwrap_or_else(|_| Found::Land(Err("This map could not be read.".into()))));
        });
    }

    pub(super) fn mapped(&mut self, Mapped(id, found): Mapped) {
        let Some(m) = self.mapping.as_mut().filter(|m| m.busy.as_ref().is_some_and(|b| b.0 == id)) else { return };
        match found.lock().unwrap().take() {
            None => {}
            Some(Found::Busy(text)) => m.busy.as_mut().unwrap().1 = text,
            Some(Found::Places(r)) => {
                m.busy = None;
                match r {
                    Ok(list) => (m.nothing, m.places) = (list.is_empty(), list),
                    Err(e) => self.state.warning = Some(e).filter(|e| !e.is_empty()),
                }
            }
            Some(Found::Land(r)) => {
                match r {
                    Ok(land) => m.ready = Some(land),
                    Err(e) => {
                        m.busy = None;
                        self.state.warning = Some(e).filter(|e| !e.is_empty());
                    }
                }
            }
        }
    }
    /// The design must not change under somebody who is in the middle of something.
    pub(super) fn tick_map(&mut self) {
        if self.mapping.as_ref().is_none_or(|m| m.ready.is_none()) || self.drag.is_some() || self.holding || self.is_halfway() {
            return;
        }
        let land = self.mapping.as_mut().and_then(|m| (m.busy = None, m.ready.take()).1);
        land.into_iter().for_each(|l| self.put_land(l));
    }

    /// Makes the model of this land, or another one if there was one already.
    fn put_land(&mut self, land: Land) {
        let (area, bytes) = (land.area, land.bytes());
        let (stamp, file, place) = (stamp(&bytes).max(1), FileBytes(Arc::new(bytes)), self.plane);
        let old = self.map_step();
        let mut made = 0;
        self.change(|d, s| {
            let step = old.unwrap_or_else(|| d.add(Op::Map { map: Map::default() }, vec![Out { place, ..Default::default() }]));
            if let Some(step) = d.step_mut(step) {
                if let Op::Map { map } = &mut step.op {
                    (map.area, map.stamp) = (area, stamp);
                }
                step.file = Some(file);
            }
            d.fit_copies();
            s.clear();
            made = step;
        });
        if let Some(m) = &mut self.mapping {
            if !m.steps.contains(&made) {
                m.steps.push(made);
            }
            (m.area, m.follow) = (Some(area), true);
        }
    }

    pub(super) fn map_with(&mut self, action: MapEdit, gesture: u64) {
        use MapEdit as E;
        let step = self.map_step();
        match action {
            E::Open { step } => self.open_map(step),
            E::Close => self.close_map(),
            E::Agree => {
                if let Err(e) = self.atlas.agree() {
                    self.state.warning = Some(e);
                }
            }
            E::Servers { servers } => {
                if let Err(e) = self.atlas.use_servers(servers) {
                    self.state.warning = Some(e);
                }
            }
            E::Search { text } => {
                self.state.warning = None;
                if !text.trim().is_empty() {
                    self.seek("Searching", move |f, stop, _| Found::Places(f.search(&text, stop)));
                } else if let Some(m) = &mut self.mapping {
                    (m.places, m.nothing) = (vec![], false);
                }
            }
            E::Area { area } => {
                if let Some(m) = &mut self.mapping {
                    m.area = Some(area.rounded());
                }
            }
            E::Get => {
                self.state.warning = None;
                let Some(area) = self.mapping.as_ref().and_then(|m| m.area) else { return };
                if let Err(e) = area.check() {
                    self.state.warning = Some(e);
                    return;
                }
                self.seek("Asking the map server", move |f, stop, tell| Found::Land(f.land(&area, stop, tell)));
            }
            E::Cancel => self.mapping.iter_mut().for_each(|m| m.stop()),
            E::File { path } => {
                self.state.warning = None;
                self.seek("Reading the file", move |f, stop, tell| Found::Land(from_file(&path, f, stop, tell)));
            }
            E::Style { action } => {
                if let Some(step) = step {
                    self.set_object(step, action, gesture);
                }
            }
            E::Rename { name } => {
                let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
                if let Some(step) = step.filter(|_| !name.is_empty()) {
                    self.change(|d, _| {
                        if let Some(Op::Map { map }) = d.step_mut(step).map(|s| &mut s.op) {
                            map.name = name;
                        }
                    });
                }
            }
            E::Restore => {
                if let Some(step) = step {
                    self.change(|d, _| d.step_mut(step).iter_mut().for_each(|s| s.outs.iter_mut().for_each(|o| o.removed = false)));
                }
            }
        }
    }

    pub(super) fn map_state(&self) -> Option<MapState> {
        let m = self.mapping.as_ref()?;
        let open = self.map();
        let size = m.area.map_or([0.0; 2], |a| a.size().to_array());
        Some(MapState {
            step: open.map(|o| o.0),
            name: open.map_or(String::new(), |o| o.1.name.clone()),
            style: open.map(|(step, map)| self.object_state(step, &map.style)),
            facts: open.and_then(|o| self.shown.maps.get(&o.0).cloned()).unwrap_or_default(),
            removed: open.and_then(|o| self.design.step(o.0)).is_some_and(|s| s.outs.iter().any(|o| o.removed)),
            area: m.area,
            size: size.map(|v| if v.is_finite() { v.round() } else { 0.0 }),
            problem: m.area.and_then(|a| a.check().err()),
            differs: m.area.is_some() && open.is_none_or(|o| Some(o.1.area) != m.area),
            places: m.places.clone(),
            nothing: m.nothing,
            busy: m.busy.as_ref().map(|b| b.1.clone()),
            agreed: self.atlas.agreed(),
            servers: self.atlas.servers(),
        })
    }
}

/// A map from a file. The heights are not in it, so they are asked for if that is allowed.
fn from_file(path: &std::path::Path, f: &Fetcher, stop: &AtomicBool, tell: &dyn Fn(&str)) -> Result<Land, String> {
    let name = file_name(path);
    if path.metadata().is_ok_and(|m| m.len() > LARGEST) {
        return Err(format!("{name} is too large. Export a smaller area."));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{name} could not be read: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{name} is not a map from OpenStreetMap."))?;
    let (raw, area) = osm_file(&text)?;
    let missing = raw.missing;
    let things = things(raw, &area);
    tell("Getting the heights of the ground");
    let (heights, heights_by) = f.heights_of(&area, stop).map_or((None, String::new()), |(h, by)| (Some(h), by));
    if stop.load(Relaxed) {
        return Err(String::new());
    }
    Ok(Land { area, taken: name, heights, heights_by, missing, things })
}
