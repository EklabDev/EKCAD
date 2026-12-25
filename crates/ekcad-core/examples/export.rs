//! Exports a design file as 3MF: `export design.ekcad out.3mf`.
use ekcad_core::{eval::Evaluator, export, file};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (design, last) = file::load(a[1].as_ref()).unwrap();
    let r = Evaluator::with(last).run(&design);
    let meshes: Vec<_> = r.bodies.iter().filter(|b| !b.used && !b.hole).map(|b| b.part.trimesh().unwrap()).collect();
    let parts: Vec<_> = meshes.iter().map(|mesh| export::Part { name: "Part", mesh }).collect();
    export::write_3mf(&parts, &[], std::fs::File::create(&a[2]).unwrap()).unwrap();
}
