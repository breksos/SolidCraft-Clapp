//! What the person at the window does, told to whoever listens (an agent host): the design in
//! front with what they selected, and the edits they made.
//!
//! Only the person's own actions are told. Whatever an agent's requests change is taken as known
//! ([`as_agent`]), so an agent never hears of its own work. Nothing is told until it has settled:
//! a drag is one selection, and a run of quick edits is one report.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use solidcraft_engine::{Sel, Snapshot};
use web_time::Instant;

use crate::SolveApp;

/// What the person has in front of them changed: the design, the sketch being edited or what is
/// selected. One report holds all of it, as a listener may keep only the last.
pub const VIEW: &str = "view";
/// The person changed a design.
pub const EDITED: &str = "edited";

/// How long something stays as it is before it is told.
const SETTLED: Duration = Duration::from_millis(600);
/// The most selection text told; the agent can read the rest with `status`.
const MAX_TEXT: usize = 2000;
/// The most edits named in one report.
const MAX_CHANGES: usize = 20;

/// Takes one report: its name ([`VIEW`] or [`EDITED`]) and its details.
pub type Listener = Box<dyn FnMut(&'static str, Value)>;

/// A value the window shows, and what of it has been told.
#[derive(Default)]
struct Followed<T> {
    told: T,
    /// What it is now, and since when, while that hasn't been told.
    now: Option<(T, Instant)>,
}

impl<T: PartialEq + Clone> Followed<T> {
    /// Takes the value as it is. True once a change has settled, which then counts as told.
    fn settled(&mut self, value: T, now: Instant) -> bool {
        if value == self.told {
            self.now = None;
            return false;
        }
        match &self.now {
            Some((seen, since)) if *seen == value => {
                if now.saturating_duration_since(*since) < SETTLED {
                    return false;
                }
                self.told = value;
                self.now = None;
                true
            }
            _ => {
                self.now = Some((value, now));
                false
            }
        }
    }

    /// The value is an agent's doing: nothing to tell.
    fn adopt(&mut self, value: T) {
        self.told = value;
        self.now = None;
    }
}

/// The design in front, the sketch being edited and what is selected.
#[derive(Clone, Default, PartialEq)]
struct View {
    design: String,
    sketch: Option<u64>,
    selection: Vec<Sel>,
}

/// One history's place: how long it is and the design its newest step holds, which every step
/// keeps a snapshot of its own of.
type Place = (usize, usize);

fn place(history: &[Snapshot]) -> Place {
    (history.len(), history.last().map_or(0, |s| Arc::as_ptr(&s.doc) as usize))
}

/// The design in front and where its undo and redo histories stand.
#[derive(Clone, PartialEq)]
struct Histories {
    design: String,
    undo: Place,
    redo: Place,
}

/// What the window has told of the person's doings.
#[derive(Default)]
pub(crate) struct Watch {
    listener: Option<Listener>,
    view: Followed<View>,
    /// The edits already accounted for.
    seen: Option<Histories>,
    /// The person's edits not yet told, when the last one was, and how many didn't fit.
    pending: Vec<String>,
    more: usize,
    since: Option<Instant>,
}

impl SolveApp {
    /// Tells `listener` what the person does from now on.
    pub fn listen_to_person(&mut self, listener: Listener) {
        self.person.listener = Some(listener);
        let view = view(self);
        self.person.view.adopt(view);
        self.person.seen = Some(histories(self));
    }
}

/// Runs `act` for an agent: what it changes is no news. What the person did before it is still told.
pub(crate) fn as_agent<R>(app: &mut SolveApp, act: impl FnOnce(&mut SolveApp) -> R) -> R {
    if app.person.listener.is_none() {
        return act(app);
    }
    note_edits(app);
    let before = view(app);
    let result = act(app);
    let after = view(app);
    if after != before {
        app.person.view.adopt(after);
    }
    app.person.seen = Some(histories(app));
    result
}

fn view(app: &SolveApp) -> View {
    let s = &app.session;
    View { design: s.document_id.clone(), sketch: s.active_sketch, selection: s.selection.clone() }
}

fn histories(app: &SolveApp) -> Histories {
    let s = &app.session;
    Histories { design: s.document_id.clone(), undo: place(&s.undo), redo: place(&s.redo) }
}

/// Takes down the edits made since the last look, as the person's.
fn note_edits(app: &mut SolveApp) {
    let now = histories(app);
    let Some(before) = app.person.seen.replace(now.clone()) else { return };
    // A design seen for the first time is as it was opened.
    if before == now || before.design != now.design {
        return;
    }
    let s = &app.session;
    let change = if now.redo.0 > before.redo.0 {
        s.redo.last().map(|step| format!("Undid: {}", step.label))
    } else if now.redo.0 < before.redo.0 && now.undo.0 > before.undo.0 {
        s.undo.last().map(|step| format!("Redid: {}", step.label))
    } else if now.undo != before.undo && now.undo.0 >= before.undo.0 {
        s.undo.last().map(|step| step.label.clone())
    } else {
        None
    };
    let Some(change) = change else { return };
    app.person.since = Some(Instant::now());
    if app.person.pending.len() < MAX_CHANGES {
        app.person.pending.push(change);
    } else {
        app.person.more = app.person.more.saturating_add(1);
    }
}

/// Each pass: tells what the person did, once it has settled.
pub(crate) fn tell(app: &mut SolveApp, ctx: &egui::Context) {
    if app.person.listener.is_none() {
        return;
    }
    let now = Instant::now();
    let mut reports: Vec<(&'static str, Value)> = Vec::new();
    note_edits(app);
    if app.person.since.is_some_and(|since| now.saturating_duration_since(since) >= SETTLED) {
        app.person.since = None;
        let changes = std::mem::take(&mut app.person.pending);
        let more = std::mem::take(&mut app.person.more);
        let mut report = json!({ "design": app.session.doc.name, "changes": changes, "unsaved": app.session.is_dirty() });
        if more > 0 {
            report["more_changes"] = json!(more);
        }
        reports.push((EDITED, report));
    }
    let seen = view(app);
    // A drag still under way hasn't selected anything yet.
    if !ctx.input(|i| i.pointer.any_down()) && app.person.view.settled(seen, now) {
        reports.push((VIEW, view_report(app)));
    }
    if app.person.since.is_some() || app.person.view.now.is_some() {
        ctx.request_repaint_after(SETTLED / 2);
    }
    if let Some(listener) = app.person.listener.as_mut() {
        for (name, report) in reports {
            listener(name, report);
        }
    }
}

/// The design in front, whether a sketch is open and what is selected.
fn view_report(app: &mut SolveApp) -> Value {
    let selection = solidcraft_engine::selection_context::selection_reply(&mut app.session);
    let selection = selection.map(|text| text.chars().take(MAX_TEXT).collect::<String>());
    let s = &app.session;
    json!({
        "design": s.doc.name, "path": s.path, "unsaved": s.is_dirty(),
        "editing_sketch": s.active_sketch, "selection": selection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn a_change_is_told_once_after_it_settles_and_never_when_an_agent_made_it() {
        let start = Instant::now();
        let mut value = Followed { told: 1, now: None };
        assert!(!value.settled(2, start));
        assert!(!value.settled(3, start + SETTLED), "still moving");
        assert!(value.settled(3, start + SETTLED * 2));
        assert!(!value.settled(3, start + SETTLED * 4), "told already");
        value.adopt(7);
        assert!(!value.settled(7, start + SETTLED * 8));
    }

    #[test]
    fn only_the_persons_own_edits_are_taken_down() {
        let mut h = crate::scenario::Harness::new();
        let told: Rc<RefCell<Vec<(&'static str, Value)>>> = Rc::default();
        let listener = Rc::clone(&told);
        h.app.listen_to_person(Box::new(move |name, report| listener.borrow_mut().push((name, report))));
        let add = |app: &mut SolveApp, name: &str| app.run("parameters.add", json!({ "name": name, "expression": "5 mm" })).map(|_| ());
        as_agent(&mut h.app, |app| add(app, "from_the_agent")).unwrap();
        tell(&mut h.app, &h.ctx);
        assert!(h.app.person.pending.is_empty(), "the agent's edit is no news");
        add(&mut h.app, "from_the_person").unwrap();
        tell(&mut h.app, &h.ctx);
        assert_eq!(h.app.person.pending.len(), 1, "the person's edit is");
        as_agent(&mut h.app, |app| app.run("edit.undo", json!({})).map(|_| ())).unwrap();
        tell(&mut h.app, &h.ctx);
        assert_eq!(h.app.person.pending.len(), 1, "an agent's undo adds nothing");
        h.app.run("edit.undo", json!({})).unwrap();
        tell(&mut h.app, &h.ctx);
        assert!(h.app.person.pending.last().is_some_and(|c| c.starts_with("Undid: ")), "{:?}", h.app.person.pending);
        h.app.person.since = Some(Instant::now() - SETTLED);
        tell(&mut h.app, &h.ctx);
        assert!(told.borrow().iter().any(|(name, report)| *name == EDITED && report["changes"].as_array().is_some_and(|c| c.len() == 2)));
    }
}
