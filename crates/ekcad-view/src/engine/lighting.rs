//! The lithophane or the light card that is open. Beside the 3D view, the
//! interface shows the picture to crop, and what it looks like in front of a light.

use super::objects::ObjectEdit;
use super::*;
use ekcad_core::formula::evaluate;
use ekcad_core::litho::{self, CARD, Look, PICTURE, Reading};
use ekcad_core::object::{Object, Value, Values};

/// Points in the lit picture. More would not be seen, but be slower.
const POINTS: usize = 90_000;
/// The longer side of the picture that is cropped, in dots.
const SOURCE: u32 = 900;

pub(super) struct Lighting {
    /// None until there is a picture. It is kept when undo takes it away.
    step: Option<StepId>,
    /// The settings while there is no picture yet.
    draft: Object,
    camera: Camera,
    pub follow: bool,
    glow: bool,
    /// Without the white, so that one sees the layers of color inside, all or only one.
    inks: Inks,
    lit: Lit,
    /// The surface that glows in the 3D view.
    model: Option<Rc<Model>>,
}

/// What of a picture in color is shown in the 3D view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Inks {
    /// All that is printed. The white hides the colors.
    Print,
    #[default]
    All,
    Cyan,
    Magenta,
    Yellow,
    Black,
}
impl Inks {
    /// Whether a piece is shown, by its place in the lithophane.
    fn shows(self, piece: u8) -> bool {
        match self {
            Inks::Print => true,
            Inks::All => piece != 0,
            one => piece > 4 || piece == one as u8 - 1,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LightEdit {
    /// Without a step, the next picture makes a new lithophane.
    Open { step: Option<StepId> },
    Close,
    Style { action: ObjectEdit },
    /// How much is left out on each side, in percent.
    Crop { left: f64, right: f64, top: f64, bottom: f64 },
    /// Light behind it in the 3D view.
    Glow { on: bool },
    /// The layers of color without the white around them, in the 3D view.
    Inks { show: Inks },
    /// The card that measures a filament, by its place in the palette.
    Card { spool: u8 },
    /// After how many millimetres half of the light is left. None is the usual value again.
    Measured { spool: u8, half: Option<f64> },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LightState {
    pub step: Option<StepId>,
    pub card: bool,
    pub style: ObjectState,
    pub glow: bool,
    /// None while it is not in color.
    pub inks: Option<Inks>,
    /// The pictures have changed when this has.
    pub revision: u64,
    pub problem: Option<String>,
    /// With the frame, in mm.
    pub size: [f64; 2],
    /// Left, right, top and bottom, in percent.
    pub crop: [f64; 4],
    /// The filaments in it: the setting, the place in the palette, and its value.
    pub spools: Vec<(String, u8, f64)>,
    pub reading: Option<Reading>,
}

/// Both pictures. The interface asks for them separately.
#[derive(Clone, Default)]
pub struct Lit {
    revision: u64,
    look: Option<Arc<Look>>,
    source: Option<Arc<Source>>,
    problem: Option<String>,
}
struct Source {
    key: u64,
    size: [u32; 2],
    png: Vec<u8>,
}

impl PartialEq for Lit {
    fn eq(&self, o: &Self) -> bool {
        self.revision == o.revision
    }
}
impl std::fmt::Debug for Lit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Lit({})", self.revision)
    }
}

/// Addresses of both pictures that a web page can show, with their sizes.
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pictures {
    pub revision: u64,
    pub source: Option<(String, [u32; 2])>,
    pub lit: Option<(String, [u32; 2])>,
}

impl Lit {
    pub fn pictures(&self) -> Pictures {
        let link = |png: &[u8]| format!("data:image/png;base64,{}", base64(png));
        Pictures {
            revision: self.revision,
            source: self.source.as_ref().map(|s| (link(&s.png), s.size)),
            lit: self.look.as_ref().and_then(|l| Some((link(&l.png().ok()?), l.count.map(|n| n as u32)))),
        }
    }
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c.iter().chain([&0, &0]).take(3).fold(0, |n, b| n << 8 | *b as usize);
        for i in 0..4 {
            out.push(if i <= c.len() { SIGNS[n >> (18 - 6 * i) & 63] as char } else { '=' });
        }
    }
    out
}

/// Whether an object belongs to this mode.
pub(super) fn is_ours(op: &Op) -> bool {
    matches!(op, Op::Object { object } if [PICTURE, CARD].contains(&object.maker.as_str()))
}

/// The colors that steps ask for, also those that are turned off.
fn colors_in(design: &Design, except: &[StepId]) -> Vec<u8> {
    let mut all = vec![];
    for s in design.steps.iter().filter(|s| !except.contains(&s.id)) {
        all.extend(s.outs.iter().filter(|o| !o.removed).flat_map(|o| o.color.into_iter().chain(o.faces.iter().map(|f| f.1))));
        if let Some(o) = s.op.object() {
            all.extend(o.shown().filter_map(|s| if let Some(Value::Color(c)) = o.values.get(&s.key) { Some(*c) } else { None }));
        }
    }
    all
}

/// Pictures in color that came from another design keep their filaments. Says so
/// if that changed something.
pub(super) fn carry_inks(d: &mut Design, from: &Design, new: &[BodyId], mut used: Vec<u8>) -> Option<String> {
    const KEYS: [&str; 3] = ["cyan", "magenta", "yellow"];
    let (theirs, mut told) = (ekcad_core::color::complete(&from.filaments), None);
    let mut steps: Vec<StepId> = new.iter().map(|b| b.0).collect();
    steps.dedup();
    used.extend(colors_in(d, &steps));
    for id in steps {
        let Some(Op::Object { object }) = d.step(id).map(|s| &s.op).filter(|op| is_ours(op)) else { continue };
        if object.values.get("kind") != Some(&"color".into()) || !object.is_lit() {
            continue;
        }
        let old = KEYS.map(|k| if let Some(Value::Color(c)) = object.values.get(k) { *c as usize & 7 } else { 0 });
        let ours = ekcad_core::color::complete(&d.filaments);
        if old.iter().all(|i| ours[*i].color == theirs[*i].color) {
            continue;
        }
        let mut used = used.clone();
        used.extend(["white", "frameColor", "black"].iter().filter_map(|k| if let Some(Value::Color(c)) = object.values.get(*k) { Some(*c) } else { None }));
        let (places, mut all, added) = match litho::printing_colors(&d.filaments, &used) {
            Ok(found) => found,
            Err(e) => {
                told = Some(e);
                continue;
            }
        };
        for ((key, slot), i) in KEYS.iter().zip(places).zip(old) {
            if added.iter().any(|a| a.eq_ignore_ascii_case(key)) {
                all[slot as usize] = Filament { loaded: true, ..theirs[i].clone() };
            }
            if let Some(o) = d.step_mut(id).and_then(|s| s.op.object_mut()) {
                let _ = o.set(key, Value::Color(slot));
            }
        }
        d.filaments = all;
        if !added.is_empty() {
            told = Some(format!("Added {} to your filaments, for the color picture.", added.join(", ")));
        }
    }
    told
}

impl Engine {
    fn lit_object(&self) -> Option<(StepId, &Object)> {
        let step = self.lighting.as_ref()?.step?;
        let step = self.design.active().iter().find(|s| s.id == step && s.alive())?;
        if let Op::Object { object } = &step.op { Some((step.id, object)) } else { None }
    }
    pub(super) fn light_step(&self) -> Option<StepId> {
        self.lit_object().map(|o| o.0)
    }

    pub(super) fn open_light(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        if step.is_some_and(|id| !self.design.active().iter().any(|s| s.id == id && s.alive() && is_ours(&s.op))) {
            self.state.warning = Some("This lithophane is turned off, or comes after the point the timeline is rolled back to.".into());
            return;
        }
        let (camera, glow, inks) = self.lighting.as_ref().map_or((self.camera, false, Inks::default()), |s| (s.camera, s.glow, s.inks));
        self.state.mode = Mode::Select;
        self.cut = None;
        self.drag = None;
        self.selection.clear();
        let draft = Object::new(PICTURE).expect("it is in the list");
        self.lighting = Some(Lighting { step, draft, camera, follow: true, glow, inks, lit: Lit { revision: self.next_light(), ..Default::default() }, model: None });
        self.light_up();
        self.fit();
    }

    pub(super) fn close_light(&mut self) {
        let step = self.light_step();
        if let Some(l) = self.lighting.take() {
            self.camera = l.camera;
            self.drag = None;
            self.selection = self.shown.bodies.iter().map(|b| b.id).filter(|id| Some(id.0) == step).collect();
        }
    }

    /// The design was rebuilt.
    pub(super) fn light_made(&mut self) {
        if self.lighting.as_ref().is_some_and(|l| l.follow) && self.light_step().is_some() && self.drag.is_none() {
            self.fit();
        }
    }

    fn next_light(&mut self) -> u64 {
        self.lights += 1;
        self.lights
    }

    /// Works out the pictures again, if something they depend on has changed.
    pub(super) fn light_up(&mut self) {
        let Some(l) = &self.lighting else { return };
        let mut new = Lit { revision: l.lit.revision, ..Default::default() };
        let old = l.lit.source.clone();
        if let Some((step, object)) = self.lit_object().filter(|o| o.1.is_lit()) {
            let names = &self.design.parameters;
            let file = self.design.step(step).and_then(|s| s.file.clone());
            let made = object.formulas().into_iter().map(|f| evaluate(f, names)).collect::<Result<Vec<_>, _>>().and_then(|numbers| {
                let given = object.given(&numbers, file.as_ref().map(|f| f.0.as_slice()))?.with(&self.design.filaments);
                // The picture itself only changes when it is another one, or turned.
                let key = given.picture("picture").map(|b| ekcad_core::design::stamp(b).wrapping_mul(31).wrapping_add(given.text("turn").parse().unwrap_or(0)))?;
                new.source = match old.filter(|s| s.key == key) {
                    Some(s) => Some(s),
                    None => {
                        let (w, h, png) = litho::source(&given, SOURCE)?;
                        Some(Arc::new(Source { key, size: [w, h], png }))
                    }
                };
                litho::look(&given, POINTS)
            });
            match made {
                Ok(look) => new.look = Some(Arc::new(look)),
                Err(e) => new.problem = Some(e),
            }
        }
        // The last one that worked stays, as in the 3D view.
        if new.problem.is_some() && let Some(l) = &self.lighting {
            new.look = l.lit.look.clone();
            new.source = new.source.or(l.lit.source.clone());
        }
        let model = new.look.as_ref().map(|look| Rc::new(self.glowing(look)));
        new.revision = self.next_light();
        if let Some(l) = &mut self.lighting {
            (l.lit, l.model) = (new, model);
        }
    }

    fn glowing(&self, look: &Look) -> Model {
        let [nx, ny] = look.count;
        let n = nx * ny;
        let color = |i: usize| {
            let [r, g, b] = look.colors[i % n];
            [r, g, b, 255]
        };
        let points: Vec<_> = look.surface.iter().enumerate().map(|(i, p)| GpuVertex { position: *p, normal: Vec3::Z, color: color(i) }).collect();
        let mut tris = vec![];
        for start in (0..look.surface.len()).step_by(n) {
            for (y, x) in (0..ny - 1).flat_map(|y| (0..nx - 1).map(move |x| (y, x))) {
                let [a, b, c, d] = [y * nx + x, y * nx + x + 1, (y + 1) * nx + x + 1, (y + 1) * nx + x].map(|i| (start + i) as u32);
                tris.extend([a, b, c, a, c, d]);
            }
        }
        self.gpu.model(&points, &tris)
    }

    fn in_color(&self, object: &Object) -> bool {
        object.is_lit() && object.values.get("kind") == Some(&"color".into())
    }
    /// What is shown of the colors. Black counts only while there is some.
    fn inks(&self) -> Inks {
        let chosen = self.lighting.as_ref().map_or(Inks::default(), |l| l.inks);
        let black = self.lit_object().is_some_and(|(_, o)| o.shown().any(|s| s.key == "black"));
        if chosen == Inks::Black && !black { Inks::All } else { chosen }
    }
    /// Whether this piece of the open lithophane is left out of the view, to show what is inside.
    pub(super) fn is_opened(&self, id: BodyId) -> bool {
        if self.lighting.as_ref().is_none_or(|l| l.glow) {
            return false;
        }
        // A picture without any color in it has nothing inside.
        let any = || self.items.iter().any(|i| i.id.0 == id.0 && (1..5).contains(&i.id.1));
        self.lit_object().is_some_and(|(s, o)| s == id.0 && self.in_color(o)) && !self.inks().shows(id.1) && any()
    }
    /// The layers lie on each other, so all of them together are drawn apart. This is how far
    /// one of them is moved.
    pub(super) fn spread(&self, id: BodyId) -> Vec3 {
        let layers = || self.items.iter().filter(|i| i.id.0 == id.0 && (1..5).contains(&i.id.1));
        let all = self.lighting.as_ref().is_some_and(|l| !l.glow) && self.inks() == Inks::All && (1..5).contains(&id.1);
        if !all || !self.lit_object().is_some_and(|(s, o)| s == id.0 && self.in_color(o)) {
            return Vec3::ZERO;
        }
        let Some(b) = layers().map(|i| i.part.bounds).reduce(ekcad_core::mesh::Aabb::union) else { return Vec3::ZERO };
        // Lying ones upward, and standing ones toward whoever looks at them.
        let way = if b.size().z < b.size().y { DVec3::Z } else { DVec3::NEG_Y };
        let nth = layers().filter(|i| i.id.1 < id.1).count();
        let place = self.items.iter().find(|i| i.id == id).map(|i| i.place).unwrap_or_default();
        (place.rot * way * place.scale).as_vec3() * (b.size().max_element() * 0.20 * nth as f32)
    }
    /// While the light is on, bodies are dark, and the picture is drawn over them.
    pub(super) fn is_glowing(&self, id: BodyId) -> bool {
        self.lighting.as_ref().is_some_and(|l| l.glow && l.model.is_some()) && self.light_step() == Some(id.0)
    }
    pub(super) fn glow_model(&self) -> Option<(Rc<Model>, Style)> {
        let step = self.light_step()?;
        let l = self.lighting.as_ref().filter(|l| l.glow)?;
        // It goes where the picture is.
        let item = self.items.iter().find(|i| i.id == BodyId(step, 0) && self.is_drawn(i))?;
        let style = Style { model: glam::Mat4::from(item.place.matrix().as_affine3()), look: Vec4::new(1.0, 2.0, 0.0, 0.0), ..Default::default() };
        Some((l.model.clone()?, style))
    }

    pub(super) fn light_with(&mut self, action: LightEdit, gesture: u64) {
        use LightEdit as E;
        self.state.notice = None;
        match action {
            E::Open { step } => self.open_light(step),
            E::Close => self.close_light(),
            E::Glow { on } => self.lighting.iter_mut().for_each(|l| l.glow = on),
            E::Inks { show } => self.lighting.iter_mut().for_each(|l| (l.inks, l.glow) = (show, false)),
            E::Style { action } => {
                if let Some(step) = self.light_step() {
                    return self.set_object(step, action, gesture);
                }
                self.state.warning = None;
                let Some(draft) = self.lighting.as_ref().map(|l| l.draft.clone()) else { return };
                let Some((mut new, file)) = self.changed_object(&draft, action) else { return };
                let Some(file) = file else {
                    return self.lighting.iter_mut().for_each(|l| l.draft = new.clone());
                };
                // The first picture makes the step.
                // It may be in color already, but nothing has looked for the filaments.
                let filaments = self.find_inks(None, &Object::new(PICTURE).expect("it is in the list"), &mut new);
                let place = self.plane;
                let mut made = 0;
                self.change(|d, s| {
                    made = d.add(Op::Object { object: new }, vec![Out { place, ..Default::default() }]);
                    d.step_mut(made).iter_mut().for_each(|s| s.file = Some(file.clone()));
                    if let Some(f) = filaments {
                        d.filaments = f;
                    }
                    s.clear();
                });
                if let Some(l) = &mut self.lighting {
                    (l.step, l.follow) = (Some(made), true);
                }
                self.unlit = true;
                self.state.notice = self.told.take();
            }
            E::Crop { left, right, top, bottom } => {
                let all = [("left", left), ("right", right), ("top", top), ("bottom", bottom)];
                if all.iter().any(|(_, v)| !v.is_finite()) {
                    return;
                }
                let values: Values = all.iter().map(|(k, v)| (k.to_string(), Value::Text(format!("{}", (v.clamp(0.0, 90.0) * 10.0).round() / 10.0)))).collect();
                if let Some((step, mut object)) = self.lit_object().map(|(s, o)| (s, o.clone())) {
                    object.apply(&values);
                    self.put_object(step, object, None, None, gesture);
                }
            }
            E::Card { spool } => self.add_card(spool.min(7)),
            E::Measured { spool, half } => {
                if half.is_some_and(|h| !(0.005..=20.0).contains(&h)) {
                    return self.state.warning = Some("Half of the light has to be left after 0.005 to 20 mm.".into());
                }
                let mut all = ekcad_core::color::complete(&self.design.filaments);
                let Some(f) = all.get_mut(spool as usize) else { return };
                f.light = half;
                let name = f.name.clone();
                self.change(|d, _| d.filaments = all);
                self.state.notice = Some(match half {
                    Some(_) => format!("Saved for {name}. Every lithophane with it now uses this value."),
                    None => format!("{name} has its usual value again."),
                });
            }
        }
    }

    fn add_card(&mut self, spool: u8) {
        let color = ekcad_core::color::complete(&self.design.filaments)[spool as usize].color;
        let mut card = Object::new(CARD).expect("it is in the list");
        let white = self.lit_object().and_then(|(_, o)| o.values.get("white").or(o.values.get("base")).cloned()).unwrap_or(Value::Color(6));
        let _ = card.set("kind", if litho::is_white(color) { "white" } else { "color" }.into());
        let _ = card.set("spool", Value::Color(spool));
        let _ = card.set("base", white);
        // In front of everything, so that both can be printed.
        let front = self.items.iter().filter(|i| !i.hidden && !i.used).map(|i| i.bounds.min.y).fold(f32::MAX, f32::min);
        let place = if front == f32::MAX { Placement::default() } else { Placement::at(DVec3::Y * (front as f64 - litho::CARD_HIGH - 10.0)) };
        let mut made = 0;
        self.change(|d, s| {
            made = d.add(Op::Object { object: card }, vec![Out { place, ..Default::default() }]);
            s.clear();
        });
        self.open_light(Some(made));
    }

    pub(super) fn colors_shown(&self) -> Vec<u8> {
        self.colors_on(None)
    }
    /// Colors on the bodies in the view, but for those of one step.
    fn colors_on(&self, except: Option<StepId>) -> Vec<u8> {
        let mut used = vec![];
        for b in self.shown.bodies.iter().filter(|b| Some(b.id.0) != except) {
            for c in b.part.vertices.iter().map(|v| ekcad_core::color::nearest(v.color)) {
                if !used.contains(&c) {
                    used.push(c);
                }
            }
        }
        used
    }

    /// A picture that is now in color needs cyan, magenta and yellow. Gives the
    /// filaments if new ones had to be put in.
    pub(super) fn find_inks(&mut self, step: Option<StepId>, old: &Object, new: &mut Object) -> Option<Vec<Filament>> {
        let color = |o: &Object| o.is_lit() && o.values.get("kind") == Some(&"color".into());
        if !color(new) || color(old) {
            return None;
        }
        // Colors that somebody chose already stay.
        let own = |k: &str| new.values.get(k).filter(|v| new.maker().and_then(|m| m.settings.iter().find(|s| s.key == k)).is_some_and(|s| s.start.as_ref() != Some(v))).is_some();
        if ["cyan", "magenta", "yellow"].iter().any(|k| own(k)) {
            return None;
        }
        let mut used = colors_in(&self.design, step.as_slice());
        used.extend(self.colors_on(step));
        used.extend(["white", "frameColor", "black"].iter().filter_map(|k| if let Some(Value::Color(c)) = new.values.get(*k) { Some(*c) } else { None }));
        match litho::printing_colors(&self.design.filaments, &used) {
            Ok((places, all, added)) => {
                for (key, slot) in ["cyan", "magenta", "yellow"].iter().zip(places) {
                    let _ = new.set(key, Value::Color(slot));
                }
                if !added.is_empty() {
                    self.told = Some(format!("Added {} to your filaments, for color pictures.", added.join(", ")));
                }
                (!added.is_empty()).then_some(all)
            }
            Err(e) => {
                self.told = Some(e);
                None
            }
        }
    }

    pub(super) fn lit(&self) -> Lit {
        self.lighting.as_ref().map(|l| l.lit.clone()).unwrap_or_default()
    }

    pub(super) fn light_state(&self) -> Option<LightState> {
        let l = self.lighting.as_ref()?;
        let (step, object) = self.lit_object().map_or((None, &l.draft), |(s, o)| (Some(s), o));
        let names = &self.design.parameters;
        let numbers: Option<Vec<f64>> = object.formulas().into_iter().map(|f| evaluate(f, names).ok()).collect();
        // These also show while another number is still being typed.
        let number = |k: &str| object.values.get(k).and_then(|v| if let Value::Text(t) = v { evaluate(t, names).ok() } else { None }).unwrap_or(0.0);
        let filaments = ekcad_core::color::complete(&self.design.filaments);
        let spool = |k: &&&str| if let Some(Value::Color(c)) = object.values.get(**k) { Some((k.to_string(), *c, litho::half_of(filaments.get(*c as usize)?))) } else { None };
        let file = step.and_then(|s| self.design.step(s)).and_then(|s| s.file.as_ref()).map(|f| f.0.as_slice());
        let given = numbers.and_then(|n| object.given(&n, file).ok()).map(|g| g.with(&self.design.filaments));
        let card = object.maker == CARD;
        let shown: Vec<&str> = object.shown().map(|s| s.key.as_str()).collect();
        let keys = if card { vec!["spool"] } else { vec!["white", "cyan", "magenta", "yellow", "black"] };
        Some(LightState {
            step,
            card,
            style: self.object_state(step.unwrap_or(0), object),
            glow: l.glow,
            inks: self.in_color(object).then_some(self.inks()),
            revision: l.lit.revision,
            problem: l.lit.problem.clone(),
            size: l.lit.look.as_ref().map_or([0.0; 2], |l| l.size),
            crop: if card { [0.0; 4] } else { ["left", "right", "top", "bottom"].map(number) },
            spools: keys.iter().filter(|k| shown.contains(k)).filter_map(|k| spool(&k)).collect(),
            reading: given.as_ref().filter(|_| card).map(litho::reading),
        })
    }
}
