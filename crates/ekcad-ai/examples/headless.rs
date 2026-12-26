//! EKCAD without a window, for trying the tools: `headless <folder> [yes|no]`.
//! Questions are answered as said, or wait if nothing is said.
use ekcad_view::engine::{AiEdit, Command, start};
use ekcad_view::gpu::Gpu;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (s, states) = std::sync::mpsc::channel();
    let tx = start(Gpu::instance(), None, glam::UVec2::new(1200, 800), args[0].clone().into(), move |st| _ = s.send(st.clone())).unwrap();
    tx.send(Command::Ai { action: AiEdit::Switch { on: true } }).unwrap();
    let mut last = (0, None);
    for st in states {
        if let Some(t) = st.ai.trouble {
            eprintln!("{t}");
        }
        let id = st.ai.question.as_ref().map_or(0, |q| q.id);
        if id > last.0 {
            println!("QUESTION {:?}", st.ai.question);
            if let Some(a) = args.get(1) {
                tx.send(Command::Ai { action: AiEdit::Answer { id, yes: a == "yes" } }).unwrap();
            }
            last.0 = id;
        }
        if st.warning.is_some() && st.warning != last.1 {
            println!("WARNING {:?}", st.warning);
        }
        last.1 = st.warning;
    }
}
