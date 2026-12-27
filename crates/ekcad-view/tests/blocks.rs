//! Building with blocks, with the pointer, as the interface does it.
#[path = "common/app.rs"]
mod app;
use app::*;
use ekcad_core::blocks::Form;
use ekcad_view::engine::*;

fn act(app: &mut App, action: BlockEdit) -> BlockState {
    app.act(Command::Blocks { action, gesture: 0 }).blocks.expect("blocks are open")
}
fn form(app: &mut App, key: &str) {
    act(app, BlockEdit::Form { form: Form::named(key).unwrap() });
}
fn count(app: &App) -> usize {
    app.last.blocks.as_ref().unwrap().facts.count
}

#[test]
fn blocks_are_placed_and_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    let b = act(&mut app, BlockEdit::Open { step: None });
    assert!(b.step.is_none() && b.facts.count == 0);
    app.home();
    let at = |_: &App, x: f32, y: f32, z: f32| at(x * 10.0, y * 10.0, z * 10.0);
    // One on the floor, one on top of it, and one on its side.
    let p = at(&app, 0.5, 0.5, 0.0);
    app.click(p, false);
    assert_eq!((count(&app), app.last.bodies.len()), (1, 1));
    let p = at(&app, 0.5, 0.5, 1.0);
    app.click(p, false);
    let p = at(&app, 0.5, 0.0, 0.5);
    app.click(p, false);
    let b = app.last.blocks.clone().unwrap();
    assert_eq!((b.facts.count, b.facts.pieces, b.facts.size), (3, 1, [1, 2, 2]));

    // The corner that is left gets a slope: the front of the upper block, on top of the lower one.
    form(&mut app, "slope");
    act(&mut app, BlockEdit::Color { color: 3 });
    let p = at(&app, 0.5, -0.5, 1.0);
    app.click(p, false);
    let b = app.last.blocks.clone().unwrap();
    assert_eq!((b.facts.count, b.facts.pieces), (4, 1));
    // Clicking on the slope with the same shape fills its cube.
    let p = at(&app, 0.5, -0.5, 1.5);
    app.click(p, false);
    let b = app.last.blocks.clone().unwrap();
    assert_eq!((b.facts.count, b.facts.size), (5, [1, 2, 2]));
    app.shot("blocks-small");
    app.act(Command::Undo);
    assert_eq!(count(&app), 4);

    // Taking a color, painting, swapping and removing.
    let p = at(&app, 0.5, -1.0, 0.5);
    act(&mut app, BlockEdit::Hand { hand: Hand::Pick });
    app.click(p, false);
    let b = app.last.blocks.clone().unwrap();
    assert_eq!((b.form.key(), b.hand), ("cube", Hand::Place));
    form(&mut app, "bevel");
    act(&mut app, BlockEdit::Hand { hand: Hand::Swap });
    app.click(p, false);
    act(&mut app, BlockEdit::Color { color: 5 });
    act(&mut app, BlockEdit::Hand { hand: Hand::Paint });
    app.click(p, false);
    assert_eq!(count(&app), 4);
    app.shot("blocks-swapped");
    act(&mut app, BlockEdit::Hand { hand: Hand::Remove });
    app.click(p, false);
    assert_eq!(count(&app), 3);
    // The menu is about the block under the pointer.
    let top = at(&app, 0.5, 0.5, 2.0);
    app.act(Command::Menu { at: top.into() });
    assert_eq!(app.last.blocks.as_ref().unwrap().aimed, Some("Cube"));
    act(&mut app, BlockEdit::Aimed { hand: Hand::Remove });
    assert_eq!(count(&app), 2);

    let file = dir.path().join("b.ekcad");
    act(&mut app, BlockEdit::Rename { name: "Tower".into() });
    act(&mut app, BlockEdit::Size { size: 20.0 });
    app.act(Command::Save { path: file.clone() });
    let s = app.act(Command::Open { path: file });
    assert!(s.blocks.is_none() && s.bodies.len() == 1 && s.warning.is_none(), "{:?}", s.warning);
    assert_eq!((s.steps[0].name.as_str(), s.steps[0].kind.as_str()), ("Tower", "blocks"));
    let step = s.steps[0].id;
    let s = app.act(Command::EditStep { step });
    assert_eq!(s.blocks.unwrap().size, 20.0);
    // Without its last block the model is gone, and undo brings it back.
    act(&mut app, BlockEdit::Hand { hand: Hand::Remove });
    for _ in 0..2 {
        app.home();
        let p = crate::at(10.0, 10.0, 10.0);
        app.click(p, false);
    }
    assert!(app.last.blocks.as_ref().unwrap().step.is_none() && app.last.bodies.is_empty(), "{:?}", app.last.blocks);
    app.act(Command::Undo);
    let b = app.last.blocks.clone().unwrap();
    assert_eq!((app.last.bodies.len(), b.step, b.facts.count), (1, Some(step), 1));
    app.act(Command::Blocks { action: BlockEdit::Close, gesture: 0 });
    assert!(app.last.blocks.is_none());
}

#[test]
fn lines_areas_and_mirrors() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, BlockEdit::Open { step: None });
    app.home();
    let at = |_: &App, x: f32, y: f32| at(x * 10.0, y * 10.0, 0.0);
    let (a, b) = (at(&app, 0.5, 0.5), at(&app, 5.5, 2.5));
    app.drag(a, b);
    assert_eq!(count(&app), 6, "a line goes along the longer way");
    app.act(Command::Undo);
    assert!(app.last.blocks.as_ref().unwrap().step.is_none(), "one drag is one step");
    // With shift an area.
    app.point(Phase::Hover, a, true);
    app.point(Phase::Down, a, true);
    for i in 1..=10 {
        app.point(Phase::Move, a.lerp(b, i as f32 / 10.0), true);
    }
    app.point(Phase::Up, b, true);
    app.settle();
    assert_eq!(count(&app), 18);
    // A mirror through the middle. A block on one end brings one on the other.
    let m = act(&mut app, BlockEdit::Mirror { axis: 0, on: true });
    assert_eq!(m.mirrors, [Some(6), None, None]);
    form(&mut app, "slope");
    let p = crate::at(5.0, 5.0, 10.0);
    app.click(p, false);
    assert_eq!(count(&app), 20);
    act(&mut app, BlockEdit::Hand { hand: Hand::Remove });
    app.point(Phase::Hover, p, false);
    app.settle();
    app.shot("blocks-mirror");
    app.click(p, false);
    assert_eq!(count(&app), 18);
    // Moved as a whole, and the mirror with it.
    let m = act(&mut app, BlockEdit::Shift { axis: 0, by: 2 });
    assert_eq!((m.mirrors[0], count(&app)), (Some(10), 18));
}

#[test]
fn undo_and_redo_stay_with_the_same_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, BlockEdit::Open { step: None });
    app.home();
    let (a, b) = (at(5.0, 5.0, 0.0), at(35.0, 5.0, 0.0));
    app.click(a, false);
    app.act(Command::Undo);
    assert_eq!((count(&app), app.last.bodies.len()), (0, 0));
    app.act(Command::Redo);
    assert_eq!((count(&app), app.last.bodies.len()), (1, 1));
    app.click(b, false);
    assert_eq!((count(&app), app.last.steps.len()), (2, 1));
    // Gone, begun again, and all of that undone.
    app.act(Command::Undo);
    act(&mut app, BlockEdit::Hand { hand: Hand::Remove });
    app.click(at(5.0, 5.0, 10.0), false);
    assert_eq!((count(&app), app.last.steps.len()), (0, 0));
    act(&mut app, BlockEdit::Hand { hand: Hand::Place });
    app.click(b, false);
    assert_eq!((count(&app), app.last.steps.len()), (1, 1));
    app.act(Command::Undo);
    app.act(Command::Undo);
    assert_eq!((count(&app), app.last.steps.len()), (1, 1));
}

#[test]
fn a_click_is_not_a_drag_and_option_is_for_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, BlockEdit::Open { step: None });
    app.home();
    form(&mut app, "half");
    app.click(at(5.0, 5.0, 0.0), false);
    // On top of the half block, with a hand that shakes a little.
    let p = at(5.0, 5.0, 5.0);
    app.point(Phase::Hover, p, false);
    app.point(Phase::Down, p, false);
    app.point(Phase::Move, p + glam::Vec2::new(1.0, -1.0), false);
    app.point(Phase::Up, p + glam::Vec2::new(1.0, -1.0), false);
    app.settle();
    assert_eq!(count(&app), 2);
    app.act(Command::Undo);
    // Dragging goes along the side that was clicked.
    app.drag(p, at(45.0, 5.0, 5.0));
    let b = app.last.blocks.clone().unwrap();
    assert_eq!(b.facts.size[1], 1, "{:?}", b.facts);
    app.act(Command::Undo);

    act(&mut app, BlockEdit::Hand { hand: Hand::Paint });
    let n = count(&app);
    let top = at(5.0, 5.0, 5.0);
    for phase in [Phase::Hover, Phase::Down, Phase::Up] {
        app.send(Command::Pointer { phase, x: top.x, y: top.y, button: 0, shift: false, alt: true, pressure: 0.5 });
    }
    app.settle();
    assert_eq!((count(&app), app.last.blocks.as_ref().unwrap().hand), (n - 1, Hand::Paint));
}

/// The design as it is saved.
fn saved(app: &mut App, dir: &std::path::Path) -> ekcad_core::blocks::Blocks {
    let path = dir.join("now.ekcad");
    app.act(Command::Save { path: path.clone() });
    let (design, _) = ekcad_core::file::load(&path).unwrap();
    let ekcad_core::design::Op::Blocks { blocks } = &design.steps[0].op else { panic!() };
    blocks.clone()
}

#[test]
fn colors_swaps_and_large_areas() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path());
    act(&mut app, BlockEdit::Open { step: None });
    app.home();
    app.drag(at(5.0, 5.0, 0.0), at(5.0, 35.0, 0.0));
    assert_eq!(count(&app), 4);
    // A color that all of it was given in Build stays when one block gets another.
    act(&mut app, BlockEdit::Open { step: None });
    app.act(Command::Blocks { action: BlockEdit::Close, gesture: 0 });
    let id = app.last.bodies[0].id;
    app.select(&[ekcad_core::design::BodyId(id.0, id.1)]);
    app.act(Command::SetColor { color: 6 });
    let step = id.0;
    act(&mut app, BlockEdit::Open { step: Some(step) });
    app.home();
    act(&mut app, BlockEdit::Color { color: 3 });
    act(&mut app, BlockEdit::Hand { hand: Hand::Paint });
    app.click(at(5.0, 5.0, 10.0), false);
    let mut colors: Vec<u8> = saved(&mut app, dir.path()).list.iter().map(|b| b.color).collect();
    colors.sort();
    assert_eq!(colors, [3, 6, 6, 6]);
    // Swapped on one side, it is the mirror image on the other.
    act(&mut app, BlockEdit::Mirror { axis: 1, on: true });
    form(&mut app, "slope");
    act(&mut app, BlockEdit::Hand { hand: Hand::Swap });
    app.click(at(5.0, 5.0, 10.0), false);
    let list = saved(&mut app, dir.path()).list;
    let slopes: Vec<_> = list.iter().filter(|b| b.form.key() == "slope").collect();
    assert_eq!(slopes.len(), 2);
    assert_eq!(slopes[0].mirrored(1, 4).tidy(), *slopes[1]);
    // Many round blocks at once, in three mirrors, stay within what there may be.
    for axis in 0..3 {
        act(&mut app, BlockEdit::Mirror { axis, on: true });
    }
    form(&mut app, "dome");
    let start = std::time::Instant::now();
    let (a, b) = (at(-40.0, -40.0, 0.0), glam::Vec2::new(600.0, 120.0));
    app.point(Phase::Hover, a, true);
    app.point(Phase::Down, a, true);
    for i in 1..=5 {
        app.point(Phase::Move, a.lerp(b, i as f32 / 5.0), true);
    }
    app.settle();
    println!("a large area: {:?}", start.elapsed());
    // Undo lets go of what is being dragged.
    app.act(Command::Undo);
    app.point(Phase::Up, b, true);
    app.settle();
    assert_eq!(count(&app), 4);
}
