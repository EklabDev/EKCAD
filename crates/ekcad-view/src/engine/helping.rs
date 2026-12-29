//! Work that an AI app asks for. Every call runs here on the engine thread, in
//! parts with a rebuild between them, and counts as one step for undo. What
//! belongs to one request can be taken back together.

use super::*;
use crate::link::{Link, Note};
use crate::tools::{Sort, Tool as Wish, known};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// An AI app gives up on an answer that takes longer than a minute.
const PATIENCE: Duration = Duration::from_secs(50);
/// Requests that are kept in the list.
const MOST_REQUESTS: usize = 30;

/// One call of a tool, on its way in.
#[derive(Clone, Debug)]
pub struct Call {
    pub tool: String,
    pub args: Value,
    /// The name of the AI app, and which of its conversations this is.
    pub client: String,
    pub session: String,
    pub reply: Sender<Answer>,
    /// Nobody waits for the answer anymore.
    pub gone: Arc<AtomicBool>,
    /// The connection it came through was switched off.
    pub closed: Arc<AtomicBool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub text: String,
    /// PNG files as base64.
    pub images: Vec<String>,
    pub failed: bool,
}

impl Answer {
    pub(super) fn say(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
    fn no(text: impl Into<String>) -> Self {
        Self { failed: true, ..Self::say(text) }
    }
}

/// What the person does about it.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AiEdit {
    Switch { on: bool },
    Answer { id: u32, yes: bool },
    /// Takes back everything since this request began.
    Undo { request: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiState {
    pub on: bool,
    pub trouble: Option<String>,
    pub working: Option<Working>,
    pub question: Option<Question>,
    /// The newest first.
    pub requests: Vec<RequestState>,
    /// The AI apps that were here since EKCAD was opened.
    pub apps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Working {
    pub client: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: u32,
    pub client: String,
    pub title: String,
    pub lines: Vec<String>,
    /// What the button says.
    pub yes: String,
    pub warning: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestState {
    pub id: u32,
    pub client: String,
    pub what: String,
    /// Its changes that undo can still take back.
    pub changes: usize,
    /// Changes by the person since it began, which would go too.
    pub others: usize,
    /// The running call belongs to it.
    pub open: bool,
    /// Its oldest changes made room for others, so undo does not reach them.
    pub cut: bool,
}

struct Request {
    id: u32,
    session: String,
    client: String,
    what: String,
    /// Steps it made, which it may delete without asking.
    made: HashSet<StepId>,
    cut: bool,
}

/// How a call goes on.
pub(super) enum Next {
    Done(Result<Answer, String>),
    /// Once the design is rebuilt.
    Rebuilt(Box<dyn FnOnce(&mut Engine) -> Next>),
    /// Once the worker is done with what it was given.
    Worked(Box<dyn FnOnce(&mut Engine, Ended) -> Next>),
    /// Once the person says yes.
    Asked(Question, Box<dyn FnOnce(&mut Engine) -> Next>),
}

impl From<Result<Next, String>> for Next {
    fn from(r: Result<Next, String>) -> Self {
        r.unwrap_or_else(|e| Next::Done(Err(e)))
    }
}

/// What came back from the worker.
pub(super) enum Ended {
    Checked(Result<Vec<Checked>, String>),
    Exported(Result<String, String>),
    Saved(Result<(), String>),
    Brought(PathBuf, Result<worker::Brought, String>),
}

struct Running {
    id: u32,
    /// It changes the design, so it has to keep out of the person's way.
    changes: bool,
    title: &'static str,
    session: String,
    client: String,
    request: Option<u32>,
    /// None after it was told that this takes longer.
    reply: Option<Sender<Answer>>,
    gone: Arc<AtomicBool>,
    since: Instant,
    next: Option<Next>,
    /// The entry for undo is there.
    pushed: bool,
    /// What could be redone before.
    redo: Vec<Entry>,
    selection: Vec<BodyId>,
    /// The version of the design it left behind.
    rev: u64,
    /// Steps after the first and up to the last one are its own.
    first: StepId,
    last: StepId,
    problems: HashSet<StepId>,
    /// What steps had to say before.
    said: Vec<(StepId, String)>,
    notes: Vec<String>,
}

#[derive(Default)]
pub(super) struct Helping {
    link: Option<Link>,
    trouble: Option<String>,
    queue: VecDeque<(Instant, Call)>,
    running: Option<Running>,
    /// The engine does something for the running call right now.
    acting: bool,
    ended: Option<Ended>,
    answered: Option<bool>,
    questions: u32,
    calls: u32,
    /// A formula with a named number became an ordinary number.
    pub(super) once: std::cell::Cell<bool>,
    requests: Vec<Request>,
    count: u32,
    /// Answers to calls that took too long, by conversation.
    late: Vec<(String, Answer)>,
    apps: Vec<String>,
}

impl Engine {
    // ---- On and off ----

    /// It stays on from one start to the next.
    pub(super) fn begin_help(&mut self) {
        if Note::read(&self.folder).on {
            self.switch_help(true);
        }
    }

    fn switch_help(&mut self, on: bool) {
        if on && self.help.link.is_some() {
            return;
        }
        self.help.trouble = None;
        self.help.link = None;
        if on {
            match Link::open(&self.folder, self.myself.clone()) {
                Ok(l) => self.help.link = Some(l),
                Err(e) => self.help.trouble = Some(e),
            }
            return;
        }
        self.help.trouble = Link::forget(&self.folder).err();
        for (_, call) in self.help.queue.drain(..) {
            let _ = call.reply.send(Answer::no(OFF));
        }
        // What it did so far stays, and can be taken back.
        if self.help.running.is_some() {
            self.end(Err(OFF.into()));
        }
        self.help.late.clear();
    }

    pub(super) fn quit_help(&mut self) {
        self.help.link = None;
    }

    pub(super) fn help_with(&mut self, action: AiEdit) {
        match action {
            AiEdit::Switch { on } => self.switch_help(on),
            AiEdit::Answer { id, yes } => {
                if self.question().is_some_and(|q| q.id == id) {
                    self.help.answered = Some(yes);
                }
            }
            AiEdit::Undo { request } => {
                self.leave_sculpt();
                self.finish_open();
                self.undo_request(request);
            }
        }
    }

    fn undo_request(&mut self, request: u32) {
        if let Some(first) = self.undo.iter().position(|e| e.request() == Some(request)) {
            while self.undo.len() > first {
                self.step_back(false);
            }
        }
    }

    // ---- Calls ----

    pub(super) fn called(&mut self, call: Call) {
        // It was still on its way when the person switched this off.
        if call.closed.load(Relaxed) {
            let _ = call.reply.send(Answer::no(OFF));
            return;
        }
        if !call.client.is_empty() && !self.help.apps.contains(&call.client) {
            self.help.apps.push(call.client.clone());
        }
        // Only to say hello.
        if call.tool.is_empty() {
            let _ = call.reply.send(Answer::default());
            return;
        }
        if call.tool == "wait" {
            match &mut self.help.running {
                Some(r) if r.session == call.session && (r.reply.is_none() || r.gone.load(Relaxed)) => {
                    (r.reply, r.gone, r.since) = (Some(call.reply), call.gone, Instant::now());
                }
                r if r.as_ref().is_some_and(|r| r.session == call.session) || self.help.queue.iter().any(|q| q.1.session == call.session && !q.1.gone.load(Relaxed)) => {
                    let _ = call.reply.send(Answer::say("EKCAD is still busy with another call of yours. Its own answer comes when it is done, so do not start it again."));
                }
                _ => {
                    let late = self.take_late(&call.session);
                    let _ = call.reply.send(late.unwrap_or_else(|| Answer::say("Nothing is waiting. Every call is finished.")));
                }
            }
            return;
        }
        self.help.queue.push_back((Instant::now(), call));
    }

    fn take_late(&mut self, session: &str) -> Option<Answer> {
        let i = self.help.late.iter().position(|l| l.0 == session)?;
        Some(self.help.late.remove(i).1)
    }

    /// Anything to look after soon.
    pub(super) fn is_helping(&self) -> bool {
        self.help.running.is_some() || !self.help.queue.is_empty()
    }

    pub(super) fn tick_help(&mut self) {
        while self.go_on() || self.start_next() {}
        let still = match self.question() {
            Some(q) => format!("EKCAD is waiting for the person to answer: {}", q.title),
            None => "EKCAD is still busy".into(),
        };
        while self.help.queue.front().is_some_and(|q| q.0.elapsed() > PATIENCE) {
            let call = self.help.queue.pop_front().unwrap().1;
            let _ = call.reply.send(Answer::no(format!("{still}. This was not done. Try again in a moment.")));
        }
    }

    /// What the person has to answer. After that it is no longer shown, even if
    /// the answer has to wait.
    fn question(&self) -> Option<&Question> {
        if self.help.answered.is_some() {
            return None;
        }
        match self.help.running.as_ref()?.next.as_ref()? {
            Next::Asked(q, _) => Some(q),
            _ => None,
        }
    }

    fn is_settled(&self) -> bool {
        self.shown_rev == self.rev && !self.holding && self.drag.is_none() && self.pending.is_none()
    }

    fn start_next(&mut self) -> bool {
        if self.help.running.is_some() || !self.is_settled() || self.state.busy.is_some() || self.sculpt_next.is_some() || self.begin_next.is_some() {
            return false;
        }
        let Some((since, call)) = self.help.queue.pop_front() else { return false };
        if call.gone.load(Relaxed) {
            return true;
        }
        let read = known(&call.tool).ok_or_else(|| format!("There is no tool called {}.", call.tool));
        let read = read.and_then(|k| Ok((k, Wish::read(&call.tool, call.args)?)));
        let ((title, sort), wish) = match read {
            Ok(r) => r,
            Err(e) => {
                let _ = call.reply.send(Answer::no(e));
                return true;
            }
        };
        if let Wish::StartRequest(r) = &wish {
            self.new_request(&call.session, &call.client, &r.what);
        }
        let current = self.help.requests.iter().rev().find(|r| r.session == call.session).map(|r| r.id);
        let request = match sort {
            Sort::Looks => current,
            _ => Some(current.unwrap_or_else(|| self.new_request(&call.session, &call.client, "Changes"))),
        };
        self.help.answered = None;
        self.help.ended = None;
        // Files can be written while something is open, as the person can do too.
        let files = matches!(wish, Wish::Save(_) | Wish::Export(_));
        self.help.calls += 1;
        self.help.once.set(false);
        self.help.running = Some(Running {
            id: self.help.calls,
            changes: sort != Sort::Looks && !files,
            title,
            session: call.session,
            client: call.client,
            request,
            reply: Some(call.reply),
            gone: call.gone,
            since,
            next: None,
            pushed: false,
            redo: vec![],
            selection: self.selection.clone(),
            rev: self.rev,
            first: self.design.next,
            last: self.design.next,
            problems: self.shown.problems.keys().copied().collect(),
            said: self.step_notes(),
            notes: vec![],
        });
        match self.in_the_way().filter(|_| sort != Sort::Looks && !files) {
            Some(what) => self.end(Err(format!("{what}, so nothing can be changed now. Ask them to finish it there, then try again."))),
            None => self.act(move |e| e.grant(wish)),
        }
        true
    }

    pub(super) fn in_the_way(&self) -> Option<String> {
        let what = match () {
            _ if self.sketching.is_some() => "drawing a sketch",
            _ if self.open.is_some() => "in the middle of a step",
            _ if self.live.is_some() => "sculpting",
            _ => return None,
        };
        Some(format!("The person is {what} in EKCAD"))
    }

    /// The app of the running call.
    pub(super) fn help_name(&self) -> String {
        self.help.running.as_ref().map(|r| clean(&r.client)).filter(|n| !n.is_empty()).unwrap_or("The AI app".into())
    }

    /// The number of the running call.
    pub(super) fn call_number(&self) -> Option<u32> {
        self.help.running.as_ref().map(|r| r.id)
    }

    /// A call has changed something and is not finished, so nothing else may
    /// change the design by itself.
    pub(super) fn is_halfway(&self) -> bool {
        self.help.running.as_ref().is_some_and(|r| r.pushed)
    }

    fn step_notes(&self) -> Vec<(StepId, String)> {
        self.step_rows().into_iter().filter(|s| s.active).filter_map(|s| Some((s.id, s.note?))).collect()
    }

    fn new_request(&mut self, session: &str, client: &str, what: &str) -> u32 {
        self.help.count += 1;
        let id = self.help.count;
        let what = clean(what).chars().take(120).collect();
        self.help.requests.push(Request { id, session: session.into(), client: client.into(), what, made: HashSet::new(), cut: false });
        // Those that changed nothing are not worth keeping.
        let used: HashSet<u32> = self.undo.iter().chain(&self.redo).filter_map(|e| e.request()).collect();
        let newest = |r: &Request, all: &[(u32, String)]| all.iter().rev().find(|a| a.1 == r.session).is_some_and(|a| a.0 == r.id);
        let all: Vec<_> = self.help.requests.iter().map(|r| (r.id, r.session.clone())).collect();
        self.help.requests.retain(|r| used.contains(&r.id) || newest(r, &all));
        let extra = self.help.requests.len().saturating_sub(MOST_REQUESTS);
        self.help.requests.drain(..extra);
        id
    }

    /// Whether the running call may delete this without asking.
    pub(super) fn is_its_own(&self, step: StepId) -> bool {
        let Some(run) = &self.help.running else { return false };
        step > run.first && step <= run.last || self.help.requests.iter().any(|r| Some(r.id) == run.request && r.made.contains(&step))
    }

    /// Does one part of a call. What the person has selected, the work plane and
    /// messages stay as they are.
    fn act(&mut self, work: impl FnOnce(&mut Self) -> Next) {
        let plane = (std::mem::take(&mut self.plane), self.plane_step.take());
        let told = (self.state.warning.take(), self.state.notice.take());
        let (selection, paint) = (self.selection.clone(), self.paint);
        if let Some(run) = self.help.running.as_mut().filter(|r| !r.pushed) {
            run.selection = selection.clone();
        }
        self.help.acting = true;
        let mut next = work(self);
        self.help.acting = false;
        let (warning, notice) = (self.state.warning.take(), self.state.notice.take());
        (self.plane, self.plane_step) = plane;
        (self.state.warning, self.state.notice) = told;
        self.paint = paint;
        self.select_again(selection);
        let next_step = self.design.next;
        // Edits that refuse something say so with a warning.
        if let Some(w) = warning {
            next = Next::Done(Err(w));
        }
        let Some(run) = &mut self.help.running else { return };
        run.notes.extend(notice);
        run.rev = self.rev;
        run.last = next_step;
        run.next = Some(next);
    }

    /// Selects those of these bodies that are still there.
    fn select_again(&mut self, mut ids: Vec<BodyId>) {
        let design = &self.design;
        ids.retain(|id| design.active().iter().any(|s| s.id == id.0) && design.out(*id).is_some_and(|o| !o.removed));
        self.selection = ids;
    }

    /// Goes on with the running call if it can. Says whether it did.
    fn go_on(&mut self) -> bool {
        let settled = self.is_settled();
        let in_the_way = self.in_the_way();
        let Some(run) = &mut self.help.running else { return false };
        if run.rev != self.rev {
            if run.pushed {
                self.end(Err("The person changed the design or took this back while it was being done, so it may be only half done. Look at the design again before you go on.".into()));
                return true;
            }
            // What the person added in the meantime is not the AI's.
            (run.rev, run.first, run.last) = (self.rev, self.design.next, self.design.next);
        }
        if settled && !run.pushed {
            run.problems = self.shown.problems.keys().copied().collect();
        }
        // It goes on when they are done, since leaving a sketch or a step can put
        // back what was there before.
        let in_the_way = in_the_way.filter(|_| run.changes);
        let settled = settled && in_the_way.is_none();
        let broken = settled && run.pushed;
        let broken = broken.then(|| self.shown.problems.iter().filter(|p| !run.problems.contains(p.0)).min_by_key(|p| p.0)).flatten();
        if let Some((step, problem)) = broken {
            let step = self.step_rows().into_iter().find(|s| s.id == *step).map_or(String::new(), |s| format!(" {}:", s.name));
            let text = format!("This does not work, so all of this call was taken back.{step} {problem}");
            self.end(Err(text));
            return true;
        }
        match &run.next {
            Some(Next::Done(Ok(_))) if !settled => {}
            Some(Next::Done(_)) => {
                let Some(Next::Done(result)) = run.next.take() else { unreachable!() };
                self.end(result);
                return true;
            }
            Some(Next::Rebuilt(_)) if settled => {
                let Some(Next::Rebuilt(then)) = run.next.take() else { unreachable!() };
                self.act(then);
                return true;
            }
            Some(Next::Worked(_)) if self.help.ended.is_some() && settled => {
                let Some(Next::Worked(then)) = run.next.take() else { unreachable!() };
                let ended = self.help.ended.take().unwrap();
                self.act(|e| then(e, ended));
                return true;
            }
            Some(Next::Asked(..)) if run.reply.is_some() && run.gone.load(Relaxed) => {
                self.end(Err("Nobody waits for this anymore.".into()));
                return true;
            }
            Some(Next::Asked(..)) => match self.help.answered.take() {
                Some(true) if self.state.busy.is_none() && settled => {
                    let Some(Next::Asked(_, then)) = run.next.take() else { unreachable!() };
                    self.act(then);
                    return true;
                }
                // Yes, as soon as it can be done.
                Some(true) => self.help.answered = Some(true),
                Some(false) => {
                    self.end(Err("The person said no. Do not try this again unless they ask for it.".into()));
                    return true;
                }
                None => {}
            },
            None => {
                self.end(Err("This was not finished.".into()));
                return true;
            }
            _ => {}
        }
        if run.since.elapsed() > PATIENCE
            && let Some(reply) = run.reply.take()
        {
            let what = match &run.next {
                Some(Next::Asked(q, _)) if self.help.answered.is_none() => format!("The person has not answered yet in EKCAD: {}", q.title),
                _ if in_the_way.is_some() => format!("{}, so this has to wait until they are done", in_the_way.unwrap_or_default()),
                _ => format!("{} is not finished yet", run.title),
            };
            let _ = reply.send(Answer::say(format!("{what}. Call wait to get the result. Do not start it again.")));
        }
        false
    }

    /// Finishes the running call. A failed one leaves nothing behind.
    fn end(&mut self, result: Result<Answer, String>) {
        let Some(mut run) = self.help.running.take() else { return };
        self.help.answered = None;
        self.help.ended = None;
        // Not underneath something the person has opened since. Then it stays,
        // and can be taken back like any other change.
        let on_top = matches!(self.undo.last(), Some(Entry::Design(s)) if s.request == run.request) && self.in_the_way().is_none();
        if result.is_err() && run.pushed && run.rev == self.rev && on_top {
            if let Some(Entry::Design(s)) = self.undo.pop() {
                let selection = self.selection.clone();
                self.put_design(*s);
                self.select_again(selection);
                self.redo = std::mem::take(&mut run.redo);
            }
            run.pushed = false;
        }
        if run.pushed
            && let Some(r) = self.help.requests.iter_mut().find(|r| Some(r.id) == run.request)
        {
            r.made.extend(self.design.steps.iter().map(|s| s.id).filter(|id| *id > run.first && *id <= run.last));
        }
        if result.is_ok() && run.pushed {
            let new = |n: &(StepId, String)| !run.said.contains(n);
            run.notes.extend(self.step_notes().into_iter().filter(new).map(|(id, n)| format!("Note on s{id}: {n}")));
        }
        if result.is_ok() && self.help.once.take() {
            run.notes.push("Formulas with named numbers were worked out once here. These sizes and places do not follow when the number changes.".into());
        }
        let mut answer = result.unwrap_or_else(Answer::no);
        for n in run.notes.drain(..) {
            answer.text = format!("{}\n{n}", answer.text);
        }
        // An answer that nobody hears is kept, or it might all be done twice.
        match run.reply.filter(|_| !run.gone.load(Relaxed)) {
            Some(reply) => {
                if let Some(late) = self.take_late(&run.session) {
                    answer.text = format!("(An earlier call is finished now: {})\n\n{}", late.text, answer.text);
                }
                let _ = reply.send(answer);
            }
            None => {
                answer.text = format!("{}: {}", run.title, answer.text);
                self.help.late.push((run.session, answer));
                let extra = self.help.late.len().saturating_sub(MOST_REQUESTS);
                self.help.late.drain(..extra);
            }
        }
    }

    // ---- What the rest of the engine tells ----

    /// Whether an AI app is doing something at this moment.
    pub(super) fn is_acting(&self) -> bool {
        self.help.acting
    }

    /// One call is one step for undo, whatever it does. Gives back what is still
    /// to be kept.
    pub(super) fn bundle(&mut self, entry: Entry) -> Option<Entry> {
        let Some(run) = self.help.running.as_mut().filter(|_| self.help.acting) else { return Some(entry) };
        let Entry::Design(mut s) = entry else { return Some(entry) };
        if std::mem::replace(&mut run.pushed, true) {
            return None;
        }
        (s.request, s.selection) = (run.request, run.selection.clone());
        run.redo = std::mem::take(&mut self.redo);
        Some(Entry::Design(s))
    }

    /// The first change of the newest request stays when others make room.
    pub(super) fn keep_first(&mut self, dropped: usize) -> Option<usize> {
        let running = self.help.running.as_ref().and_then(|r| r.request);
        let newest = running.or(self.help.requests.last().map(|r| r.id));
        let first = self.undo.iter().position(|e| newest.is_some() && e.request() == newest).filter(|f| *f < dropped);
        let gone: HashSet<u32> = self.undo[..dropped].iter().filter_map(|e| e.request()).filter(|r| first.is_none() || Some(*r) != newest).collect();
        self.help.requests.iter_mut().filter(|r| gone.contains(&r.id)).for_each(|r| r.cut = true);
        first
    }

    /// Takes what the running call waits for.
    pub(super) fn worked(&mut self, done: Done) -> Option<Done> {
        let late = |call: Option<u32>| call.is_some() && call != self.call_number();
        if matches!(&done, Done::Brought { call, .. } if late(*call)) {
            // The call that wanted this file is over, so it goes nowhere.
            self.state.busy = None;
            return None;
        }
        if !matches!(self.help.running.as_ref().and_then(|r| r.next.as_ref()), Some(Next::Worked(_))) || self.help.ended.is_some() {
            return Some(done);
        }
        self.help.ended = Some(match &done {
            Done::Checked(r) => Ended::Checked(r.clone()),
            Done::Exported(r) => Ended::Exported(r.clone()),
            Done::Saved { what: Saving::Design { .. }, result, .. } => Ended::Saved(result.clone()),
            Done::Brought { .. } => {
                let Done::Brought { path, result, .. } = done else { unreachable!() };
                self.state.busy = None;
                self.help.ended = Some(Ended::Brought(path, result));
                return None;
            }
            _ => return Some(done),
        });
        Some(done)
    }

    /// Another design took the place of this one.
    pub(super) fn forget_requests(&mut self) {
        self.help.requests.clear();
        if self.help.running.is_some() {
            self.help.running.iter_mut().for_each(|r| r.pushed = false);
            self.end(Err("The person opened another design in the meantime.".into()));
        }
    }

    pub(super) fn ai_state(&self) -> AiState {
        let run = self.help.running.as_ref();
        let request = |r: &Request| {
            let first = self.undo.iter().position(|e| e.request() == Some(r.id));
            let since = first.map_or(&[][..], |f| &self.undo[f..]);
            let changes = since.iter().filter(|e| e.request() == Some(r.id)).count();
            let open = run.is_some_and(|run| run.request == Some(r.id));
            RequestState { id: r.id, client: r.client.clone(), what: r.what.clone(), changes, others: since.len() - changes, open, cut: r.cut }
        };
        AiState {
            on: self.help.link.is_some(),
            trouble: self.help.trouble.clone(),
            working: run.map(|r| Working { client: r.client.clone(), title: r.title.into() }),
            question: self.question().cloned(),
            requests: self.help.requests.iter().rev().map(request).collect(),
            apps: self.help.apps.clone(),
        }
    }

    pub(super) fn ask(&mut self, title: String, lines: Vec<String>, yes: &str, warning: Option<String>, then: impl FnOnce(&mut Self) -> Next + 'static) -> Next {
        self.help.questions += 1;
        let client = self.help.running.as_ref().map_or(String::new(), |r| clean(&r.client).chars().take(60).collect());
        // Names and paths come from the AI app, and must not look like something else.
        let lines = lines.iter().map(|l| fitting(&clean(l))).collect();
        Next::Asked(Question { id: self.help.questions, client, title: fitting(&clean(&title)), lines, yes: yes.into(), warning }, Box::new(then))
    }

    /// Takes back the last change of this conversation, or its whole request.
    pub(super) fn undo_own(&mut self, whole: bool) -> Result<Answer, String> {
        let request = self.help.running.as_ref().and_then(|r| r.request).ok_or("There is nothing to undo.")?;
        let mine = |e: &Entry| e.request() == Some(request);
        let first = self.undo.iter().position(mine).ok_or("There is nothing to undo in this request.")?;
        let from = if whole { first } else { self.undo.len() - 1 };
        if !self.undo[from..].iter().all(mine) {
            return Err("The person changed something after that, so only they can undo it, with Undo in EKCAD.".into());
        }
        let count = self.undo.len() - from;
        (0..count).for_each(|_| self.step_back(false));
        let mut told = if count == 1 { "Took back the last change.".into() } else { format!("Took back {count} changes.") };
        if whole && self.help.requests.iter().any(|r| r.id == request && r.cut) {
            told += " The oldest changes of this request are too far back for undo, so they are still there.";
        }
        Ok(Answer::say(told))
    }

    /// The design as it was before the running request changed anything.
    pub(super) fn before_request(&self) -> Option<&Design> {
        let request = self.help.running.as_ref()?.request;
        self.undo.iter().find(|e| request.is_some() && e.request() == request).and_then(|e| if let Entry::Design(s) = e { Some(&s.design) } else { None })
    }
}

/// Letters that cannot be seen, or that turn others around.
pub(super) fn is_odd(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}
fn clean(text: &str) -> String {
    text.chars().map(|c| if is_odd(c) { ' ' } else { c }).collect::<String>().trim().into()
}
/// Long ones lose their middle, since the end of a path matters most.
fn fitting(text: &str) -> String {
    let all: Vec<char> = text.chars().collect();
    if all.len() <= 260 { text.into() } else { format!("{} … {}", all[..90].iter().collect::<String>(), all[all.len() - 160..].iter().collect::<String>()) }
}

const OFF: &str = "The person switched the AI connection off in EKCAD.";
