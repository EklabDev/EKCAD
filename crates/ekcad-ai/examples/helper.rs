//! The helper alone, for tests: `helper <folder>`.
fn main() {
    let folder = std::env::args().nth(1).expect("the folder of EKCAD's data");
    if let Err(e) = ekcad_ai::run(folder.into()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
