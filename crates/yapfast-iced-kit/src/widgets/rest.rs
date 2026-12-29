//! The pointer at rest: what lies over a call shows while the pointer moves
//! on it, and goes once it has rested there, or left.

use std::time::{Duration, Instant};

use iced::{
    Element, Event,
    advanced::{Shell, mouse},
    window,
};

use super::{At, Hooks, Inner, Wrap};

/// `child`, saying `true` as the pointer begins to move on it and `false`
/// once it has rested for `after`, or left. `awake` is what it said last, as
/// the app keeps it; while `kept` (a menu is open from it) it stays awake.
/// At rest the pointer is hidden over it.
pub fn rests<'a, M: 'a>(
    child: impl Into<Element<'a, M>>,
    awake: bool,
    kept: bool,
    after: Duration,
    says: impl Fn(bool) -> M + 'a,
) -> Element<'a, M> {
    Wrap::new(
        child,
        Rests {
            awake,
            kept,
            after,
            says: Box::new(says),
        },
    )
    .into()
}

struct Rests<'a, M> {
    awake: bool,
    kept: bool,
    after: Duration,
    says: Box<dyn Fn(bool) -> M + 'a>,
}

/// When the pointer last moved on it, and what was said since the view was
/// last built, so each change is said once.
#[derive(Default)]
struct Rest {
    moved: Option<Instant>,
    said: Option<bool>,
    began: bool,
}

impl<M> Rests<'_, M> {
    fn say(&self, state: &mut Rest, awake: bool, shell: &mut Shell<'_, M>) {
        if state.said.unwrap_or(self.awake) != awake {
            state.said = Some(awake);
            shell.publish((self.says)(awake));
        }
    }
}

impl<M> Hooks<M> for Rests<'_, M> {
    type State = Rest;

    fn diff(&self, state: &mut Rest) {
        state.said = None;
    }

    fn update(
        &mut self,
        state: &mut Rest,
        event: &Event,
        at: At,
        shell: &mut Shell<'_, M>,
        child: &mut Inner<'_, '_, M>,
    ) {
        match event {
            Event::Mouse(mouse::Event::CursorLeft) if !self.kept => {
                state.moved = None;
                self.say(state, false, shell);
            }
            Event::Mouse(_) if at.cursor.is_over(at.bounds) => {
                let now = Instant::now();
                state.moved = Some(now);
                self.say(state, true, shell);
                shell.request_redraw_at(now + self.after);
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if !self.kept => {
                state.moved = None;
                self.say(state, false, shell);
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                // As it opens it shows what lies over it for a moment.
                if !state.began {
                    state.began = true;
                    state.moved = Some(*now);
                    self.say(state, true, shell);
                }
                if !self.kept && state.said.unwrap_or(self.awake) {
                    match state.moved {
                        Some(moved) if *now < moved + self.after => {
                            shell.request_redraw_at(moved + self.after);
                        }
                        _ => self.say(state, false, shell),
                    }
                }
            }
            _ => {}
        }
        child.update(shell);
    }

    fn interaction(
        &self,
        _state: &Rest,
        at: At,
        child: mouse::Interaction,
    ) -> mouse::Interaction {
        if !self.awake && !self.kept && at.cursor.is_over(at.bounds) {
            mouse::Interaction::Hidden
        } else {
            child
        }
    }
}
