//! Building with blocks: what the pointer is on, where the next block would
//! go, and lines and areas of blocks that are drawn in one go.

use super::*;
use ekcad_core::blocks::{self, Block, Blocks, Facts, Form, Yard};
use glam::IVec3;

/// So many blocks can be placed with one drag.
const LONG: i32 = 100;
/// Of more new blocks than this only the outline is shown.
const SHOWN: usize = 400;
/// With more blocks than this their edges are not drawn.
const LINED: usize = 3000;
const PALE: Rgba = [120, 205, 255, 255];
const RED: Rgba = [235, 90, 80, 255];

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Hand {
    #[default]
    Place,
    Remove,
    Paint,
    /// Puts the chosen block in the place of another.
    Swap,
    /// Takes shape, turn and color from a block.
    Pick,
}

/// Where a drag began.
struct Start {
    block: Block,
    /// The direction of the side it is on.
    dir: DVec3,
    /// Where the pointer was on that side, in blocks, and on the screen.
    spot: DVec3,
    at: Vec2,
    moved: bool,
}

pub(super) struct Blocking {
    /// The models that were open here, the newest last. Undo may take one away and bring it back.
    steps: Vec<StepId>,
    pub camera: Camera,
    pub follow: bool,
    hand: Hand,
    form: Form,
    /// How it is turned while it stands on the floor.
    turn: u8,
    color: u8,
    /// It stands on the side it is put on, and not always on the floor.
    stick: bool,
    /// Twice where the mirrors are, in blocks.
    mirrors: [Option<i32>; 3],
    size: f64,
    name: String,
    /// What a click would do: blocks that come, blocks it is about, and whether it can be done.
    next: Vec<Block>,
    about: Vec<usize>,
    blocked: bool,
    /// The pointer is not over the view.
    away: bool,
    from: Option<Start>,
    /// The block a menu is about.
    aimed: Option<usize>,
    facts: Facts,
    /// The edges of all blocks, while there are not too many.
    edges: Vec<[Vec3; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum BlockEdit {
    /// Without a step it starts a new model.
    Open { step: Option<StepId> },
    Close,
    Hand { hand: Hand },
    /// The block to place next.
    Form { form: Form },
    Color { color: u8 },
    /// Turns it to the side, or over. Backwards too.
    Spin { by: i32 },
    Tip { by: i32 },
    Stick { on: bool },
    /// Null takes the mirror away. It starts in the middle of the model.
    Mirror { axis: usize, on: bool },
    /// Half a block to one side or the other.
    MoveMirror { axis: usize, by: i32 },
    /// The side of a block in millimetres.
    Size { size: f64 },
    Rename { name: String },
    /// All blocks, by whole blocks.
    Shift { axis: usize, by: i32 },
    /// The block that the menu is about.
    Aimed { hand: Hand },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockState {
    pub step: Option<StepId>,
    pub name: String,
    pub size: f64,
    pub hand: Hand,
    pub form: Form,
    pub color: u8,
    pub stick: bool,
    pub mirrors: [Option<i32>; 3],
    pub facts: Facts,
    /// The name of the block that a menu is about.
    pub aimed: Option<&'static str>,
}

impl Engine {
    fn blocks(&self) -> Option<(StepId, &Blocks)> {
        let steps = &self.blocking.as_ref()?.steps;
        let step = self.design.active().iter().filter(|s| s.alive()).rfind(|s| steps.contains(&s.id))?;
        if let Op::Blocks { blocks } = &step.op { Some((step.id, blocks)) } else { None }
    }
    pub(super) fn blocks_step(&self) -> Option<StepId> {
        self.blocks().map(|b| b.0)
    }
    fn block_list(&self) -> &[Block] {
        self.blocks().map_or(&[], |b| &b.1.list)
    }
    /// The blocks in the colors they are seen in: a color that all of the body was given covers their own.
    fn seen_blocks(&self) -> Vec<Block> {
        let all = self.blocks_step().and_then(|s| self.design.out(BodyId(s, 0))?.color);
        self.block_list().iter().map(|b| Block { color: all.unwrap_or(b.color), ..*b }).collect()
    }
    /// Undo may have changed anything about the open model, or taken it away.
    pub(super) fn check_blocks(&mut self) {
        let now = self.blocks().map(|(_, b)| (b.size, b.name.clone()));
        let facts = blocks::facts(self.block_list());
        let list = self.block_list();
        let edges = if list.len() <= LINED { list.iter().flat_map(blocks::edges).map(|e| e.map(|p| p.as_vec3())).collect() } else { vec![] };
        if let Some(b) = &mut self.blocking {
            if let Some((size, name)) = now {
                (b.size, b.name) = (size, name);
            }
            (b.facts, b.edges) = (facts, edges);
            (b.next, b.about, b.from, b.aimed) = (vec![], vec![], None, None);
        }
    }

    pub(super) fn open_blocks(&mut self, step: Option<StepId>) {
        self.state.warning = None;
        let old = match step {
            None => None,
            Some(step) => match self.design.active().iter().find(|s| s.id == step && s.alive()).map(|s| &s.op) {
                Some(Op::Blocks { blocks }) => Some(blocks.clone()),
                _ => {
                    self.state.warning = Some("These blocks are turned off, or come after the point the timeline is rolled back to.".into());
                    return;
                }
            },
        };
        let camera = self.blocking.as_ref().map_or(self.camera, |b| b.camera);
        self.state.mode = Mode::Select;
        self.cut = None;
        self.selection.clear();
        let now = old.unwrap_or_default();
        self.blocking = Some(Blocking {
            steps: step.into_iter().collect(),
            camera,
            follow: true,
            hand: Hand::Place,
            form: Form::default(),
            // Slopes go down towards the front.
            turn: 2,
            color: now.list.last().map_or(1, |b| b.color),
            stick: true,
            mirrors: [None; 3],
            size: now.size,
            name: now.name,
            next: vec![],
            about: vec![],
            blocked: false,
            away: true,
            from: None,
            aimed: None,
            facts: Default::default(),
            edges: vec![],
        });
        self.check_blocks();
        self.fit();
    }

    pub(super) fn close_blocks(&mut self) {
        let step = self.blocks_step();
        if let Some(b) = self.blocking.take() {
            self.camera = b.camera;
            self.drag = None;
            self.selection = step.map(|s| BodyId(s, 0)).into_iter().collect();
        }
    }

    pub(super) fn blocks_made(&mut self) {
        if self.blocking.as_ref().is_some_and(|b| b.follow) && self.blocks_step().is_some() && self.drag.is_none() {
            self.blocking.iter_mut().for_each(|b| b.follow = false);
            self.fit_again();
        }
    }

    /// Where the blocks are, with their size: one block is 1 long in there.
    fn yard(&self) -> Placement {
        let id = self.blocks_step().map(|s| BodyId(s, 0));
        // It may be part of a group that was moved.
        let place = id.and_then(|id| Some(outer(&self.design, id).then(&self.design.out(id)?.place))).unwrap_or(self.plane);
        Placement { scale: place.scale * self.blocking.as_ref().map_or(1.0, |b| b.size), ..place }
    }
    fn yard_ray(&self, at: Vec2) -> (DVec3, DVec3) {
        let (eye, ray) = self.ray(at);
        let back = self.yard().inverse();
        (back.point(eye), back.rot * ray)
    }

    /// The block under the pointer, or the floor: which cube, the direction of its side, and the spot on it.
    fn aim_block(&self, at: Vec2) -> Option<(Option<usize>, IVec3, DVec3, DVec3)> {
        let (eye, ray) = self.yard_ray(at);
        let list = self.block_list();
        if let Some((i, far, n)) = blocks::hit(list, eye, ray) {
            return Some((Some(i), IVec3::from(list[i].at), n, eye + ray * far));
        }
        let far = -eye.z / ray.z;
        let p = eye + ray * far;
        (eye.z > 0.0 && ray.z < -1e-3 && p.truncate().abs().max_element() < 200.0).then(|| (None, IVec3::new(p.x.floor() as i32, p.y.floor() as i32, 0), DVec3::Z, p))
    }

    /// The block that would be placed there.
    fn next_block(&self, on: Option<usize>, cube: IVec3, normal: DVec3) -> Option<(Block, DVec3)> {
        let b = self.blocking.as_ref()?;
        let list = self.block_list();
        let make = |at: IVec3, dir: DVec3, flip: Option<DVec3>| {
            let turn = if b.stick { blocks::after(b.turn, blocks::upright(dir)) } else { b.turn };
            let turn = flip.map_or(turn, |axis| blocks::after(turn, blocks::about(axis, 2)));
            Block { at: at.to_array(), form: b.form, turn, color: b.color }.tidy()
        };
        if on.is_none() {
            return Some((make(cube, normal, None), normal));
        }
        let yard = Yard::new(list);
        let holds = |b: &Block| yard.fits(b) && yard.against(b).next().is_some();
        let main = DVec3::from(blocks::nearest(normal));
        // The way the side faces most comes first. A slanted side faces more than one way.
        let mut ways: Vec<DVec3> = (0..3).filter(|k| normal[*k].abs() > 0.1).map(|k| DVec3::AXES[k] * normal[k].signum()).collect();
        ways.sort_by(|a, b| b.dot(normal).total_cmp(&a.dot(normal)));
        // What is left of the same cube, then the next cube, then the same cube the other way round.
        let within = [make(cube, main, None)];
        let beside = ways.iter().map(|w| make(cube + w.as_ivec3(), *w, None));
        let turned = DVec3::AXES.map(|a| make(cube, main, Some(a)));
        let all: Vec<Block> = within.into_iter().chain(beside).chain(turned).collect();
        let good = all.iter().find(|b| holds(b)).or(all[1..].iter().find(|b| yard.fits(b))).or(all.get(1))?;
        let dir = (IVec3::from(good.at) - cube).as_dvec3();
        Some((*good, if dir == DVec3::ZERO { main } else { dir }))
    }

    /// The same in every mirror, each only once.
    fn mirrored(&self, list: Vec<Block>) -> Vec<Block> {
        let Some(b) = &self.blocking else { return list };
        let mut all = list;
        for (axis, twice) in b.mirrors.iter().enumerate().filter_map(|(k, m)| Some((k, (*m)?))) {
            let others: Vec<_> = all.iter().map(|b| b.mirrored(axis, twice).tidy()).collect();
            all.extend(others);
        }
        let mut seen = std::collections::HashSet::new();
        all.retain(|b| seen.insert((b.at, b.turn, b.form)));
        all
    }

    pub(super) fn hover_blocks(&mut self, at: Vec2) {
        let aim = self.aim_block(at);
        let Some(b) = &self.blocking else { return };
        let (hand, started) = (b.hand, b.from.is_some());
        let list = self.block_list();
        let (mut next, mut about, mut blocked) = (vec![], vec![], false);
        if let Some((on, cube, normal, _)) = aim {
            match (hand, on) {
                (Hand::Place, _) => {
                    if let Some((block, _)) = self.next_block(on, cube, normal) {
                        let yard = Yard::new(list);
                        next = self.mirrored(vec![block]);
                        blocked = !yard.fits(&block);
                        next.retain(|b| blocked || yard.fits(b));
                    }
                }
                (_, Some(i)) => about = self.alike(i),
                _ => {}
            }
        }
        let Some(b) = &mut self.blocking else { return };
        b.away = false;
        if started {
            // While dragging, blocks are gathered.
            about.retain(|i| !b.about.contains(i));
            b.about.extend(about);
        } else {
            (b.next, b.about, b.blocked) = (next, about, blocked);
        }
    }

    pub(super) fn leave_blocks(&mut self) {
        self.blocking.iter_mut().for_each(|b| (b.next, b.about, b.away) = (vec![], vec![], true));
    }

    /// A block and what it looks like in the mirrors.
    fn alike(&self, i: usize) -> Vec<usize> {
        let list = self.block_list();
        let wanted = self.mirrored(vec![list[i].tidy()]);
        let mut all: Vec<usize> = list.iter().enumerate().filter(|(_, b)| wanted.iter().any(|w| w.at == b.at && w.form == b.form && w.turn == b.tidy().turn)).map(|(i, _)| i).collect();
        all.sort_by_key(|k| *k != i);
        all
    }

    pub(super) fn press_blocks(&mut self, at: Vec2, alt: bool) -> Option<Drag> {
        // With the Option key it is the other way round, for this once.
        let mut back = None;
        if alt && let Some(b) = &mut self.blocking {
            back = Some(b.hand);
            b.hand = if b.hand == Hand::Remove { Hand::Place } else { Hand::Remove };
        }
        self.hover_blocks(at);
        let aim = self.aim_block(at);
        let start = aim.and_then(|(on, cube, n, spot)| {
            let (block, dir) = self.next_block(on, cube, n)?;
            Some(Start { block, dir, spot, at, moved: false })
        });
        let b = self.blocking.as_mut()?;
        if b.hand == Hand::Place && aim.is_some() || !b.about.is_empty() {
            b.from = start;
            return Some(Drag::Blocks { back });
        }
        b.hand = back.unwrap_or(b.hand);
        Some(Drag::Orbit { click: false })
    }

    /// Lines of blocks, and with shift whole areas.
    pub(super) fn drag_blocks(&mut self, at: Vec2, shift: bool) {
        let Some(b) = &mut self.blocking else { return };
        if b.hand != Hand::Place {
            return self.hover_blocks(at);
        }
        let Some(from) = &mut b.from else { return };
        // A hand is never quite still while it clicks.
        from.moved |= (at - from.at).length() > 3.0;
        if !from.moved {
            return;
        }
        let (first, dir, spot) = (from.block, from.dir, from.spot);
        let copies = 1 << b.mirrors.iter().flatten().count();
        let (eye, ray) = self.yard_ray(at);
        let k = (0..3).max_by(|a, b| dir[*a].abs().total_cmp(&dir[*b].abs())).unwrap();
        // Along the side that was clicked.
        let far = (spot[k] - eye[k]) / ray[k];
        if !far.is_finite() || far <= 0.0 {
            return;
        }
        let mut to = (eye + ray * far).floor().as_ivec3() - spot.floor().as_ivec3();
        to[k] = 0;
        to = to.clamp(IVec3::splat(-LONG), IVec3::splat(LONG));
        let (u, v) = ((k + 1) % 3, (k + 2) % 3);
        if !shift {
            let less = if to[u].abs() < to[v].abs() { u } else { v };
            to[less] = 0;
        }
        // No more than there may be, with what the mirrors add.
        let room = blocks::MOST.saturating_sub(self.block_list().len()) / copies;
        let is_full = (to[u].abs() + 1) as usize * (to[v].abs() + 1) as usize > room;
        let mut all = vec![];
        'all: for i in 0..=to[u].abs() {
            for j in 0..=to[v].abs() {
                if all.len() >= room {
                    break 'all;
                }
                let mut at = first.at;
                (at[u], at[v]) = (at[u] + i * to[u].signum(), at[v] + j * to[v].signum());
                all.push(Block { at, ..first });
            }
        }
        let all = self.mirrored(all);
        let next: Vec<Block> = { let yard = Yard::new(self.block_list()); all.into_iter().filter(|b| yard.fits(b)).collect() };
        if let Some(b) = &mut self.blocking {
            b.blocked = next.is_empty();
            b.next = next;
        }
        self.state.warning = is_full.then(|| format!("There can be at most {} blocks.", blocks::MOST));
    }

    pub(super) fn drop_blocks(&mut self, at: Vec2, back: Option<Hand>) {
        let Some(b) = &mut self.blocking else { return };
        b.from = None;
        let hand = b.hand;
        let (next, about) = (std::mem::take(&mut b.next), std::mem::take(&mut b.about));
        let blocked = b.blocked;
        if hand != Hand::Place || !blocked {
            self.do_blocks(hand, next, about);
        }
        self.hand_back(back);
        self.hover_blocks(at);
    }

    /// Takes up the tool from before the Option key again.
    pub(super) fn hand_back(&mut self, back: Option<Hand>) {
        if let (Some(b), Some(hand)) = (&mut self.blocking, back) {
            b.hand = hand;
        }
    }

    fn do_blocks(&mut self, hand: Hand, next: Vec<Block>, about: Vec<usize>) {
        let Some(b) = &self.blocking else { return };
        let (form, color) = (b.form, b.color);
        let mut list = self.seen_blocks();
        let mirrors: Vec<(usize, i32)> = b.mirrors.iter().enumerate().filter_map(|(k, m)| Some((k, (*m)?))).collect();
        match hand {
            Hand::Place => {
                // Mirrors may bring two blocks to the same place.
                let mut new = std::collections::HashMap::<[i32; 3], Vec<Block>>::new();
                for b in next {
                    let near = new.entry(b.at).or_default();
                    if near.is_empty() || Yard::new(near).fits(&b) {
                        near.push(b);
                        list.push(b);
                    }
                }
            }
            Hand::Remove => {
                let mut i = 0;
                list.retain(|_| (!about.contains(&i), i += 1).0);
            }
            Hand::Paint => about.iter().for_each(|i| list[*i].color = color),
            Hand::Swap => {
                // They stay turned as they were, as far as there is room for the new shape.
                let mut done = std::collections::HashSet::new();
                let mut full = false;
                for i in about {
                    if done.contains(&i) {
                        continue;
                    }
                    // What stands in the mirrors gets the mirror image of the new block.
                    let mut pairs = vec![(list[i].tidy(), Block { form, color, ..list[i] }.tidy())];
                    for (axis, twice) in &mirrors {
                        let others: Vec<_> = pairs.iter().map(|(a, b)| (a.mirrored(*axis, *twice).tidy(), b.mirrored(*axis, *twice).tidy())).collect();
                        pairs.extend(others);
                    }
                    for (k, (old, new)) in pairs.into_iter().enumerate() {
                        let same = |o: &Block| (o.at, o.form, o.tidy().turn) == (old.at, old.form, old.turn);
                        let Some(j) = (if k == 0 { Some(i) } else { list.iter().position(same) }).filter(|j| done.insert(*j)) else { continue };
                        let rest: Vec<Block> = list.iter().enumerate().filter(|(k, o)| *k != j && o.at == new.at).map(|(_, o)| *o).collect();
                        if Yard::new(&rest).fits(&new) {
                            list[j] = new;
                        } else {
                            full = true;
                        }
                    }
                }
                if full {
                    self.put_blocks(list);
                    self.state.warning = Some("There is no room for this block there.".into());
                    return;
                }
            }
            Hand::Pick => {
                let Some(one) = about.first().map(|i| list[*i]) else { return };
                if let Some(b) = &mut self.blocking {
                    (b.form, b.turn, b.color, b.hand) = (one.form, one.turn, one.color, Hand::Place);
                    // It is turned as it was there, wherever it goes.
                    b.stick = b.stick && one.turn < 4;
                }
                return;
            }
        }
        self.put_blocks(list);
    }

    fn put_blocks(&mut self, list: Vec<Block>) {
        if list == self.seen_blocks() {
            return;
        }
        if list.len() > blocks::MOST {
            self.state.warning = Some(format!("There can be at most {} blocks.", blocks::MOST));
            return;
        }
        let Some(b) = &self.blocking else { return };
        let (old, place) = (self.blocks_step(), self.plane);
        let new = Blocks { name: b.name.clone(), size: b.size, list };
        self.state.warning = None;
        let mut made = None;
        self.change(|d, s| match old {
            // Nothing is left of it.
            Some(step) if new.list.is_empty() => {
                d.remove_step(step);
            }
            Some(step) => d.step_mut(step).iter_mut().for_each(|s| {
                s.op = Op::Blocks { blocks: new.clone() };
                // By now each block has the color that all of them were given.
                s.outs[0].color = None;
            }),
            None => {
                made = Some(d.add(Op::Blocks { blocks: new.clone() }, vec![Out { place, ..Default::default() }]));
                s.clear();
            }
        });
        if let Some(b) = &mut self.blocking {
            b.steps.extend(made);
            b.follow = false;
        }
        self.check_blocks();
    }

    pub(super) fn blocks_with(&mut self, action: BlockEdit, gesture: u64) {
        use BlockEdit as E;
        let list = self.seen_blocks();
        let middle = |k: usize| list.iter().map(|b| b.at[k]).min().zip(list.iter().map(|b| b.at[k]).max()).map_or(1, |(a, b)| a + b + 1);
        let step = self.blocks_step();
        let Some(b) = &mut self.blocking else {
            if let E::Open { step } = action {
                self.open_blocks(step);
            }
            return;
        };
        match action {
            E::Open { step } => return self.open_blocks(step),
            E::Close => return self.close_blocks(),
            E::Hand { hand } => b.hand = hand,
            E::Form { form } => {
                b.form = form;
                if b.hand != Hand::Swap {
                    b.hand = Hand::Place;
                }
            }
            E::Color { color } => b.color = color.min(PALETTE.len() as u8 - 1),
            E::Spin { by } => b.turn = blocks::after(b.turn, blocks::about(DVec3::Z, by)),
            E::Tip { by } => b.turn = blocks::after(b.turn, blocks::about(DVec3::X, by)),
            E::Stick { on } => b.stick = on,
            E::Mirror { axis, on } => _ = b.mirrors.get_mut(axis).map(|m| *m = on.then(|| middle(axis))),
            E::MoveMirror { axis, by } => _ = b.mirrors.get_mut(axis).and_then(|m| m.as_mut()).map(|m| *m = (*m + by.clamp(-10, 10)).clamp(-2 * blocks::FAR, 2 * blocks::FAR)),
            E::Size { size } => {
                if !(blocks::SIDES[0]..=blocks::SIDES[1]).contains(&size) {
                    self.state.warning = Some(format!("Blocks can be {} to {} mm large.", blocks::SIDES[0], blocks::SIDES[1]));
                    return;
                }
                b.size = size;
                self.state.warning = None;
                self.set_blocks(step, gesture, |b| b.size = size);
            }
            E::Rename { name } => {
                let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
                if !name.is_empty() {
                    b.name = name.clone();
                    self.set_blocks(step, 0, |b| b.name = name.clone());
                }
            }
            E::Shift { axis, by } if axis < 3 && !list.is_empty() => {
                let by = by.clamp(-blocks::FAR, blocks::FAR);
                if list.iter().all(|b| (b.at[axis] + by).abs() <= blocks::FAR) {
                    b.mirrors[axis] = b.mirrors[axis].map(|m| m + 2 * by);
                    self.put_blocks(list.into_iter().map(|mut b| { b.at[axis] += by; b }).collect());
                }
            }
            E::Shift { .. } => {}
            E::Aimed { hand } => {
                if let Some(i) = b.aimed.take().filter(|i| *i < list.len()) {
                    let about = self.alike(i);
                    self.do_blocks(hand, vec![], about);
                }
            }
        }
        if self.blocking.as_ref().is_some_and(|b| !b.away) {
            self.hover_blocks(self.pointer);
        }
    }

    fn set_blocks(&mut self, step: Option<StepId>, gesture: u64, edit: impl Fn(&mut Blocks)) {
        let Some(step) = step else { return };
        let put = |d: &mut Design| {
            if let Some(Op::Blocks { blocks }) = d.step_mut(step).map(|s| &mut s.op) {
                edit(blocks);
            }
        };
        if gesture != 0 && self.gesture == (gesture, self.rev) {
            put(&mut self.design);
            self.touch();
        } else {
            self.change(|d, _| put(d));
        }
        self.gesture = (gesture, self.rev);
        self.check_blocks();
    }

    pub(super) fn menu_blocks(&mut self, at: Vec2) {
        let aimed = self.aim_block(at).and_then(|a| a.0);
        self.blocking.iter_mut().for_each(|b| b.aimed = aimed);
    }

    pub(super) fn draw_blocks(&self, f: &mut Frame) {
        let Some(b) = &self.blocking else { return };
        let (yard, list) = (self.yard(), self.block_list());
        let m = yard.matrix();
        let floor = Placement { pos: yard.point(DVec3::NEG_Z * 0.01), rot: yard.rot, scale: 1.0 };
        handles::grid(&mut f.lines, &floor, 20, yard.scale, [150, 158, 175, 150], [120, 126, 140, 70]);
        // A hair closer to the eye than the sides they are on.
        let eye = self.camera.eye();
        for [p, q] in &b.edges {
            let [p, q] = [p, q].map(|p| { let p = m.transform_point3(p.as_dvec3()).as_vec3(); p + (eye - p) * 0.002 });
            handles::line(&mut f.lines, p, q, [0, 0, 0, 110]);
        }
        let color = |c: Rgba| if b.blocked { RED } else { c };
        // Outlines of each while there are few, and one around all of a large area.
        let cube = |at: [i32; 3], grow: f32| {
            let low = IVec3::from(at).as_vec3();
            Aabb { min: low - grow, max: low + 1.0 + grow }
        };
        let busy = self.drag.as_ref().is_some_and(|d| !matches!(d, Drag::Blocks { .. }));
        if !busy && !b.next.is_empty() {
            let shown = if b.next.len() <= SHOWN { blocks::corners(&blocks::preview(&b.next)) } else { vec![] };
            for (position, normal, c) in shown {
                let [r, g, b, _] = color(c);
                f.sheets.push(GpuVertex { position: m.transform_point3(position.as_dvec3()).as_vec3(), normal: (yard.rot * normal.as_dvec3()).as_vec3(), color: [r, g, b, 190] });
            }
            if b.next.len() <= 64 {
                b.next.iter().for_each(|n| handles::box_lines(&mut f.top_lines, &cube(n.at, 0.0), &m, color(PALE)));
            } else {
                let all = b.next.iter().map(|n| cube(n.at, 0.0)).reduce(|a, b| a.union(b)).unwrap();
                handles::box_lines(&mut f.top_lines, &all, &m, color(PALE));
            }
        }
        if !busy {
            let tone = match b.hand {
                Hand::Remove => RED,
                Hand::Paint | Hand::Swap => rgba(b.color),
                _ => PALE,
            };
            for i in b.about.iter().filter(|i| **i < list.len()) {
                for grow in [0.0, 0.02] {
                    handles::box_lines(&mut f.top_lines, &cube(list[*i].at, grow), &m, tone);
                }
            }
        }
        // The mirrors, a little larger than the model.
        let all = list.iter().map(|b| cube(b.at, 0.0)).reduce(|a, b| a.union(b)).unwrap_or(Aabb { min: Vec3::new(-3.0, -3.0, 0.0), max: Vec3::new(4.0, 4.0, 4.0) });
        for (k, twice) in b.mirrors.iter().enumerate().filter_map(|(k, m)| Some((k, (*m)?))) {
            let (mut low, mut high) = (all.min.as_dvec3() - 1.0, all.max.as_dvec3() + 1.0);
            (low[k], high[k]) = (twice as f64 / 2.0, twice as f64 / 2.0);
            let (u, v) = ((k + 1) % 3, (k + 2) % 3);
            let c = [(0, 0), (1, 0), (1, 1), (0, 1)].map(|(i, j)| {
                let mut p = low;
                (p[u], p[v]) = ([low, high][i][u], [low, high][j][v]);
                m.transform_point3(p).as_vec3()
            });
            let tone = [[235, 90, 80], [90, 190, 100], [84, 142, 245]][k];
            for i in 0..4 {
                handles::line(&mut f.lines, c[i], c[(i + 1) % 4], [tone[0], tone[1], tone[2], 255]);
            }
            for i in [0, 1, 2, 0, 2, 3] {
                f.sheets.push(GpuVertex { position: c[i], normal: Vec3::Z, color: [tone[0], tone[1], tone[2], 34] });
            }
        }
    }

    pub(super) fn block_state(&self) -> Option<BlockState> {
        let b = self.blocking.as_ref()?;
        Some(BlockState {
            step: self.blocks_step(),
            name: b.name.clone(),
            size: b.size,
            hand: b.hand,
            form: b.form,
            color: b.color,
            stick: b.stick,
            mirrors: b.mirrors,
            facts: b.facts.clone(),
            aimed: b.aimed.and_then(|i| self.block_list().get(i)).map(|b| b.form.name()),
        })
    }
}
