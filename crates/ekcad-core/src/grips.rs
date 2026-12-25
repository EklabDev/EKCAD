//! Handles on pieces of track: what can be dragged in the view, where it is,
//! and what it changes.

use crate::track::*;
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// One thing about a piece that a handle changes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Knob {
    Length,
    Rise,
    Slope,
    Radius,
    Angle,
    Height,
    Platform,
    Shift,
    Turns,
    Gap,
    /// How far an end leans.
    Lean(usize),
    /// Where one of the ends of a turntable is.
    Way(usize),
    /// Of a piece that is not attached: its direction, and how high it is.
    Turn,
    Lift,
}

/// A handle, in the coordinates of the track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    pub knob: Knob,
    pub at: DVec3,
    /// Which way it is drawn, and roughly where it goes when it gets larger.
    pub dir: DVec3,
    pub value: f64,
}

impl Knob {
    pub fn label(self) -> &'static str {
        match self {
            Self::Length => "Length",
            Self::Rise => "Height change",
            Self::Slope => "Slope",
            Self::Radius => "Radius",
            Self::Angle | Self::Way(_) => "Angle",
            Self::Height | Self::Lift => "Height",
            Self::Platform => "Platform",
            Self::Shift => "Shift",
            Self::Turns => "Turns",
            Self::Gap => "Between tracks",
            Self::Lean(_) => "Lean",
            Self::Turn => "Direction",
        }
    }
    pub fn unit(self) -> &'static str {
        match self {
            Self::Slope | Self::Angle | Self::Way(_) | Self::Lean(_) | Self::Turn => "°",
            Self::Turns => "",
            _ => "mm",
        }
    }
    /// Values that a drag stops at.
    pub fn step(self, track: &Track) -> f64 {
        match self {
            // An eighth of a piece is the smallest there is.
            Self::Length => track.unit / 8.0,
            Self::Slope | Self::Angle | Self::Way(_) | Self::Lean(_) | Self::Turn => 5.0,
            Self::Turns => 0.25,
            Self::Radius => 5.0,
            _ => 1.0,
        }
    }
}

/// The handles that a piece has.
fn knobs(track: &Track, p: &Piece) -> Vec<Knob> {
    let f = track.fields_of(p);
    let leans = f.auto_bank || !f.grounded();
    let mut out = match &p.kind {
        Kind::Straight { .. } => vec![Knob::Length, Knob::Rise],
        Kind::Curve { .. } => vec![Knob::Angle, Knob::Radius, Knob::Rise],
        Kind::Ride { go: Go::Straight, .. } => vec![Knob::Length, Knob::Slope],
        Kind::Ride { .. } => vec![Knob::Angle, Knob::Radius, Knob::Slope],
        Kind::Helix { .. } => vec![Knob::Turns, Knob::Radius, Knob::Rise],
        Kind::Junction { fork: Fork::Y, .. } => vec![Knob::Angle, Knob::Radius],
        Kind::Junction { .. } => vec![Knob::Length, Knob::Angle, Knob::Radius],
        Kind::Form { form: Form::ThreeWay, .. } => vec![Knob::Length, Knob::Angle, Knob::Radius],
        Kind::Form { form, .. } if form.has_gap() => vec![Knob::Length, Knob::Gap],
        Kind::Form { .. } => vec![Knob::Length],
        Kind::Turntable { ways, .. } => [Knob::Length].into_iter().chain((0..ways.len()).map(Knob::Way)).collect(),
        Kind::Crossing { .. } => vec![Knob::Length, Knob::Angle],
        Kind::Bridge { .. } => vec![Knob::Length, Knob::Height],
        Kind::Station { .. } => vec![Knob::Length, Knob::Platform],
        Kind::Buffer { .. } => vec![Knob::Length],
        Kind::Loop { .. } => vec![Knob::Radius, Knob::Shift],
        Kind::Corkscrew { .. } => vec![Knob::Length, Knob::Radius],
        Kind::Ways { .. } | Kind::Path { .. } | Kind::Link { .. } | Kind::Own { .. } => vec![],
    };
    if leans && matches!(p.kind, Kind::Straight { .. } | Kind::Curve { .. } | Kind::Ride { .. } | Kind::Helix { .. } | Kind::Bridge { .. }) {
        out.extend([Knob::Lean(0), Knob::Lean(1)]);
    }
    if p.on.is_none() && !matches!(p.kind, Kind::Link { .. }) {
        out.extend([Knob::Turn, Knob::Lift]);
    }
    out
}

fn value(track: &Track, p: &Piece, s: &Solid, k: Knob) -> Option<f64> {
    let f = track.fields_of(p);
    Some(match (k, &p.kind) {
        (Knob::Turn, _) => p.yaw,
        (Knob::Lift, _) => p.at.z,
        (Knob::Lean(i), _) => s.tilts.get(i)? * if i == 0 { -1.0 } else { 1.0 },
        (
            Knob::Length,
            Kind::Straight { length, .. }
            | Kind::Ride { length, .. }
            | Kind::Junction { length, .. }
            | Kind::Form { length, .. }
            | Kind::Turntable { length, .. }
            | Kind::Crossing { length, .. }
            | Kind::Bridge { length, .. }
            | Kind::Station { length, .. }
            | Kind::Buffer { length }
            | Kind::Corkscrew { length, .. },
        ) => length.mm(track.unit),
        (Knob::Rise, Kind::Straight { rise, .. } | Kind::Curve { rise, .. } | Kind::Helix { rise, .. }) => *rise,
        (Knob::Slope, Kind::Ride { slope, .. }) => slope[1],
        (Knob::Radius, Kind::Loop { radius, .. } | Kind::Corkscrew { radius, .. }) => *radius,
        (Knob::Radius, _) => f.radius,
        (Knob::Angle, Kind::Crossing { angle, .. }) => *angle,
        (Knob::Angle, _) => f.angle,
        (Knob::Height, Kind::Bridge { height, .. }) => *height,
        (Knob::Platform, Kind::Station { platform, .. }) => *platform,
        (Knob::Shift, Kind::Loop { shift, .. }) => *shift,
        (Knob::Turns, Kind::Helix { turns, .. }) => *turns,
        (Knob::Gap, Kind::Form { gap, .. }) => *gap,
        (Knob::Way(i), Kind::Turntable { ways, .. }) => *ways.get(i)?,
        _ => return None,
    })
}

/// Gives one of these a new value, within reason.
pub fn set(track: &mut Track, id: u32, k: Knob, v: f64) -> Result<(), String> {
    if !v.is_finite() {
        return Err("That is not a number.".into());
    }
    let unit = track.unit;
    let p = track.piece_mut(id).ok_or("This piece is gone.")?;
    match (k, &mut p.kind) {
        (Knob::Turn, _) => p.yaw = v.rem_euclid(360.0),
        (Knob::Lift, _) => p.at.z = v,
        (Knob::Lean(i), _) => {
            let mut both = p.tilt();
            *both.get_mut(i).ok_or("It has no such end.")? = Some(v.clamp(-180.0, 180.0));
            p.own.insert("tilt".into(), serde_json::json!(both));
        }
        (
            Knob::Length,
            Kind::Straight { length, .. }
            | Kind::Ride { length, .. }
            | Kind::Junction { length, .. }
            | Kind::Form { length, .. }
            | Kind::Turntable { length, .. }
            | Kind::Crossing { length, .. }
            | Kind::Bridge { length, .. }
            | Kind::Station { length, .. }
            | Kind::Buffer { length }
            | Kind::Corkscrew { length, .. },
        ) => {
            // Stays a part of the unit length if it is one.
            let eighths = v / unit * 8.0;
            let whole = (eighths - eighths.round()).abs() < 1e-6 && eighths.round() >= 1.0;
            *length = if whole { Len::Units(eighths.round() / 8.0) } else { Len::Mm(v.max(3.0)) };
        }
        (Knob::Rise, Kind::Straight { rise, .. } | Kind::Curve { rise, .. } | Kind::Helix { rise, .. }) => *rise = v,
        (Knob::Slope, Kind::Ride { go, slope, .. }) => {
            let most = if *go == Go::Straight { 80.0 } else { 60.0 };
            slope[1] = v.clamp(-most, most);
        }
        (Knob::Radius, Kind::Loop { radius, .. }) => *radius = v.clamp(5.0, 1000.0),
        (Knob::Radius, Kind::Corkscrew { radius, .. }) => *radius = v.clamp(2.0, 1000.0),
        (Knob::Radius, _) => _ = p.own.insert("radius".into(), v.into()),
        (Knob::Angle, Kind::Crossing { angle, .. }) => *angle = v.clamp(15.0, 165.0),
        (Knob::Angle, kind) => {
            let most = if matches!(kind, Kind::Junction { .. } | Kind::Form { .. }) { 120.0 } else { 360.0 };
            p.own.insert("angle".into(), v.clamp(5.0, most).into());
        }
        (Knob::Height, Kind::Bridge { height, .. }) => *height = v,
        (Knob::Platform, Kind::Station { platform, .. }) => *platform = v.clamp(5.0, 300.0),
        (Knob::Shift, Kind::Loop { shift, .. }) => *shift = v,
        (Knob::Turns, Kind::Helix { turns, .. }) => *turns = v.clamp(0.25, 20.0),
        (Knob::Gap, Kind::Form { gap, .. }) => *gap = v.max(1.0),
        (Knob::Way(i), Kind::Turntable { ways, .. }) => *ways.get_mut(i).ok_or("It has no such end.")? = (v + 180.0).rem_euclid(360.0) - 180.0,
        _ => return Err("This piece has no such setting.".into()),
    }
    Ok(())
}

/// Where a handle is on a piece that stands on its own.
fn place(track: &Track, p: &Piece, s: &Solid, k: Knob) -> Option<(DVec3, DVec3)> {
    let up = DVec3::Z;
    let f = &s.fields;
    let end = |i: usize| s.centers.get(i).map(|c| (c.pos, c.dir()));
    let mid = |r: &Route| r.spot(r.length() / 2.0);
    // The way that bends, and the one that shows how long it is.
    let bends = match p.kind {
        Kind::Junction { fork: Fork::Y, .. } => 0,
        Kind::Junction { .. } | Kind::Form { .. } => 1,
        _ => 0,
    };
    let out = |spot: &Spot, left: bool| if left { -spot.left() } else { spot.left() };
    Some(match k {
        Knob::Length => match &p.kind {
            // Only one end has a connector.
            Kind::Buffer { .. } => {
                let e = *s.routes.first()?.spots.last()?;
                (e.p, e.t)
            }
            Kind::Form { form: Form::TurningLoop, .. } => {
                let far = s.routes.first()?.spots.iter().max_by(|a, b| a.p.distance(s.at).total_cmp(&b.p.distance(s.at)))?;
                (far.p, (far.p - s.at).normalize_or(DVec3::X))
            }
            Kind::Turntable { length, .. } => {
                let x = s.routes.first()?.spots[0].t;
                (s.at + x * length.mm(track.unit), x)
            }
            Kind::Form { form: Form::CrossCurves | Form::Triangle, .. } => end(1)?,
            Kind::Form { form: Form::Delta, .. } => end(1)?,
            Kind::Form { form: Form::Fan, .. } => {
                let r = s.routes.first()?.spots[0];
                let e = s.routes.last()?.spots.last()?;
                (e.p, r.t)
            }
            _ => end(1)?,
        },
        Knob::Angle => match p.kind {
            Kind::Crossing { .. } => {
                let (at, d) = end(3)?;
                (at, up.cross(d))
            }
            Kind::Junction { .. } | Kind::Form { .. } => end(bends + 1)?,
            _ => end(1)?,
        },
        Knob::Turns => end(1)?,
        Knob::Rise | Knob::Slope => (end(1)?.0, up),
        Knob::Radius => match p.kind {
            Kind::Loop { .. } | Kind::Corkscrew { .. } => {
                let top = s.routes.first()?.spots.iter().max_by(|a, b| a.p.z.total_cmp(&b.p.z))?;
                (top.p, up)
            }
            _ => {
                let r = s.routes.get(bends)?;
                let q = mid(r);
                let left = r.spots[0].t.cross(r.spots.last()?.t).z;
                // For a whole turn, the start and the end say nothing.
                let left = match p.kind {
                    Kind::Helix { left, .. } => left,
                    _ => left > 0.0,
                };
                (q.p, out(&q, left) * DVec3::new(1.0, 1.0, 0.0))
            }
        },
        Knob::Height => (mid(s.routes.first()?).p, up),
        Knob::Platform => {
            let Kind::Station { sides, platform, .. } = p.kind else { return None };
            let q = mid(s.routes.first()?);
            let side = q.left() * if sides == Sides::Right { -1.0 } else { 1.0 };
            let near = f.half().max(f.lanes_at()[0] + track.vehicle.width / 2.0 + 1.2);
            (q.p + side * (near + platform), side)
        }
        Knob::Shift => {
            let q = s.routes.first()?.spots[0];
            (end(1)?.0, q.left())
        }
        Knob::Gap => {
            let Kind::Form { form, left, .. } = p.kind else { return None };
            let first = s.routes.first()?;
            let side = first.spots[0].left() * if left || form == Form::Fan { 1.0 } else { -1.0 };
            let far = s.routes.iter().filter_map(|r| r.spots.last()).max_by(|a, b| a.p.dot(side).total_cmp(&b.p.dot(side)))?;
            (far.p, side)
        }
        Knob::Lean(i) => {
            let r = s.routes.first()?;
            let q = if i == 0 { r.spots[0] } else { *r.spots.last()? };
            (q.at(f.half() + 4.0, f.height), -q.u)
        }
        Knob::Way(i) => {
            let (at, d) = end(i + 1)?;
            (at, up.cross(d))
        }
        Knob::Turn => {
            let d = DVec3::new(s.yaw.to_radians().cos(), s.yaw.to_radians().sin(), 0.0);
            (s.at - d * (f.half() + 12.0), -up.cross(d))
        }
        Knob::Lift => (s.at, up),
    })
}

/// The piece by itself, standing where it is.
fn alone(track: &Track, solved: &Solved, id: u32) -> Option<Track> {
    let mut p = track.piece(id)?.clone();
    if p.on.is_some() {
        p.free(solved);
    }
    // The lean that its neighbours give it.
    if let Some(s) = solved.piece(id).filter(|s| s.tilts.len() >= 2) {
        let own = p.tilt();
        if own.iter().any(|t| t.is_some()) {
            p.own.insert("tilt".into(), serde_json::json!([own[0].unwrap_or(-s.tilts[0]), own[1].unwrap_or(s.tilts[1])]));
        }
    }
    Some(Track { pieces: vec![p], slots: vec![], moved: vec![], shapes: track.shapes.clone(), fields: track.fields.clone(), system: String::new(), ..*track })
}

fn one(t: &Track, k: Knob) -> Option<Grip> {
    let solved = t.solve();
    let (p, s) = (&t.pieces[0], solved.pieces.first()?);
    let (at, dir) = place(t, p, s, k)?;
    Some(Grip { knob: k, at, dir, value: value(t, p, s, k)? })
}

/// All handles of a piece.
pub fn grips(track: &Track, solved: &Solved, id: u32) -> Vec<Grip> {
    let (Some(p), Some(t)) = (track.piece(id), alone(track, solved, id)) else { return vec![] };
    let now = t.solve();
    let Some(s) = now.pieces.first() else { return vec![] };
    let trial = Trial(t.clone(), id);
    let of = |k: Knob| {
        let (at, dir) = place(&t, &t.pieces[0], s, k)?;
        // Slopes and leans as they are in the track.
        let real = solved.piece(id).filter(|_| matches!(k, Knob::Lean(_)));
        let value = value(&t, &t.pieces[0], real.unwrap_or(s), k)?;
        // Which way it really goes when the value grows a little.
        let more = if k.unit() == "°" { 1.0 } else if k == Knob::Turns { 0.02 } else { 0.5 };
        let next = if k == Knob::Turns { None } else { trial.at(k, value + more) };
        let dir = next.and_then(|n| (n.at - at).try_normalize()).unwrap_or(dir);
        Some(Grip { knob: k, at, dir, value })
    };
    knobs(track, p).into_iter().filter_map(of).collect()
}

/// The same piece for trying out values, without the rest of the track.
#[derive(Clone, Debug)]
pub struct Trial(Track, u32);

impl Trial {
    pub fn new(track: &Track, solved: &Solved, id: u32) -> Option<Self> {
        Some(Self(alone(track, solved, id)?, id))
    }
    /// Where the handle would be with another value.
    pub fn at(&self, k: Knob, v: f64) -> Option<Grip> {
        let mut t = self.0.clone();
        set(&mut t, self.1, k, v).ok()?;
        t.check().ok()?;
        one(&t, k)
    }
}
