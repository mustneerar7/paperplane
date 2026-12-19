//! Undo and redo, shared by the text field and the body editor. `T` is what each of them needs
//! to go back to how it was.

use std::time::{Duration, Instant};

const TYPING_PAUSE: Duration = Duration::from_secs(1);
const MAX_UNDO: usize = 200;

/// What an edit was, to decide whether it joins the last undo step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditKind {
    Typing,
    Deleting,
    /// Always an undo step of its own.
    Step,
}

#[derive(Debug)]
pub(crate) struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    /// The kind and time of the last edit, while later ones may still join its undo step.
    group: Option<(EditKind, Instant)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            group: None,
        }
    }
}

impl<T> History<T> {
    /// Call before an edit. Asks for the current state unless the edit joins the last step.
    pub(crate) fn record(&mut self, kind: EditKind, now: Instant, current: impl FnOnce() -> T) {
        let joins = matches!(
            self.group,
            Some((last, at)) if last == kind
                && kind != EditKind::Step
                && now.saturating_duration_since(at) < TYPING_PAUSE
        );
        if !joins {
            if self.undo.len() == MAX_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(current());
        }
        self.redo.clear();
        self.group = (kind != EditKind::Step).then_some((kind, now));
    }

    /// Makes the next edit a step of its own.
    pub(crate) fn end_step(&mut self) {
        self.group = None;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }

    /// The state before the last step, in exchange for the current one.
    pub(crate) fn undo(&mut self, current: T) -> Option<T> {
        let before = self.undo.pop()?;
        self.redo.push(current);
        self.group = None;
        Some(before)
    }

    pub(crate) fn redo(&mut self, current: T) -> Option<T> {
        let after = self.redo.pop()?;
        self.undo.push(current);
        self.group = None;
        Some(after)
    }
}
