//! Short messages in the corner of the window, the latest at the bottom. They
//! come and go where they are: over a mail laid out by its sender, Windows
//! draws them on a surface of their own, which shows when it has to move.
use crate::{
    app::App,
    motion::{follow, watch_pointer},
    ui::*,
    with,
};
use std::{cell::Cell, rc::Rc, time::Duration};
use zgx::{
    compose::prelude::*,
    reactive::{Runtime, Signal},
    scene::{BoxShadow, Transform},
    semantics::{Live, Role},
};

const WIDTH: f32 = 356.;
const GAP: f32 = 8.;
const BORDER_WIDTH: f32 = 1.;
/// From the edges of the window.
const MARGIN: f32 = 24.;
/// One more, and the oldest leaves.
const MOST: usize = 3;
/// How tall one is before it is measured: one line.
const ONE_LINE: f32 = 58.;
/// How long the others take to make room, or to take it back.
const MOVE: Duration = Duration::from_millis(160);
const FADE: Duration = Duration::from_millis(140);
/// How often what is left of a message's time is counted.
const TICK: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Done,
    Failed,
}

pub struct Toast {
    pub kind: Kind,
    pub title: String,
    pub about: Option<String>,
    /// What its "Annuler" button does.
    pub undo: Option<Rc<dyn Fn()>>,
    pub stays: Duration,
}

#[derive(Clone)]
struct Shown {
    id: u64,
    toast: Rc<Toast>,
    height: f32,
    leaving: bool,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.height, self.leaving) == (other.id, other.height, other.leaving)
    }
}

/// The messages shown, oldest first.
#[derive(Clone)]
pub struct Toasts {
    all: Signal<Vec<Shown>>,
    /// The pointer is on them: their time stops.
    held: Signal<bool>,
    last: Rc<Cell<u64>>,
}

impl Toasts {
    pub fn new(runtime: &Runtime) -> Self {
        Self { all: runtime.signal(Vec::new()), held: runtime.signal(false), last: Rc::default() }
    }

    pub fn show(&self, app: &App, toast: Toast) -> u64 {
        let id = self.last.get() + 1;
        self.last.set(id);
        let mut left = toast.stays;
        let shown = Shown { id, toast: Rc::new(toast), height: ONE_LINE, leaving: false };
        self.all.update(|all| all.push(shown));
        let staying = |all: &Vec<Shown>| all.iter().filter(|shown| !shown.leaving).map(|shown| shown.id).collect();
        let staying: Vec<u64> = self.all.with_untracked(staying);
        if staying.len() > MOST {
            self.leave(staying[0]);
        }
        let toasts = self.clone();
        app.tasks.spawn(async move {
            while !left.is_zero() {
                zgx::timer::sleep(TICK).await;
                if toasts.has_left(id) {
                    break;
                }
                if !toasts.held.with_untracked(|held| *held) {
                    left = left.saturating_sub(TICK);
                }
            }
            toasts.leave(id);
            zgx::timer::sleep(FADE).await;
            toasts.all.update(|all| all.retain(|shown| shown.id != id));
        });
        id
    }

    /// It fades out; whoever counts its time takes it away.
    pub fn leave(&self, id: u64) {
        self.change(id, |shown| shown.leaving = true);
        // Nothing is left under the pointer to tell when it goes.
        if self.all.with_untracked(|all| all.iter().all(|shown| shown.leaving)) {
            self.held.set(false);
        }
    }

    fn has_left(&self, id: u64) -> bool {
        self.all.with_untracked(|all| all.iter().any(|shown| shown.id == id && shown.leaving))
    }

    fn change(&self, id: u64, change: impl FnOnce(&mut Shown)) {
        self.all.update(|all| {
            if let Some(shown) = all.iter_mut().find(|shown| shown.id == id) {
                change(shown);
            }
        });
    }
}

/// How far up the bottom of one is. `heights` from the oldest to the latest,
/// with those that leave: their place closes once they are gone.
fn bottom(heights: &[f32], at: usize) -> f32 {
    heights[at + 1..].iter().map(|height| height + GAP).sum()
}

fn total(heights: &[f32]) -> f32 {
    heights.iter().sum::<f32>() + heights.len().saturating_sub(1) as f32 * GAP
}

pub fn host(app: &App) -> View {
    let toasts = app.toasts.clone();
    let room = with!([toasts] move || {
        let heights: Vec<f32> = toasts.all.with(|all| all.iter().map(|shown| shown.height).collect());
        Styles::new().h(total(&heights))
    });
    let cards = keyed(
        with!([toasts] move || toasts.all.with(|all| all.iter().map(|shown| shown.id).collect())),
        with!([toasts] move |id: u64, cx: &mut Context| card(&toasts, id, cx)),
    );
    div()
        .absolute()
        .right(MARGIN)
        .bottom(MARGIN)
        .w(WIDTH)
        .reactive_style(room)
        .on_event(watch_pointer(toasts.held.clone()))
        .child(cards.relative().w_full().h_full())
}

fn card(toasts: &Toasts, id: u64, cx: &mut Context) -> View {
    let Some((toast, alone)) = toasts.all.with_untracked(|all| {
        let shown = all.iter().find(|shown| shown.id == id)?;
        Some((shown.toast.clone(), all.len() == 1))
    }) else {
        return div();
    };
    let leaving =
        with!([toasts] move || toasts.all.with(|all| all.iter().any(|shown| shown.id == id && shown.leaving)));
    let place = with!([toasts] move || {
        toasts.all.with(|all| {
            let heights: Vec<f32> = all.iter().map(|shown| shown.height).collect();
            all.iter().position(|shown| shown.id == id).map_or(0., |at| bottom(&heights, at))
        })
    });
    let place = follow(cx, 0., MOVE, place);
    // The others first make room for it.
    let wait = if alone { Duration::ZERO } else { MOVE };
    let entered = follow(cx, 0., wait + FADE, || 1.);
    let left = follow(cx, 0., FADE, move || if leaving() { 1. } else { 0. });
    let late = wait.as_secs_f32() / (wait + FADE).as_secs_f32();
    let style = move || {
        let entered = ((entered.get() - late) / (1. - late)).max(0.);
        // To the pixel, else its words tremble on the way.
        Styles::new().bottom(place.get().round()).opacity(entered * (1. - left.get()))
    };

    let (symbol, role, live) = match toast.kind {
        Kind::Done => (Icon::Done, Role::Status, Live::Polite),
        Kind::Failed => (Icon::Failed, Role::Alert, Live::Assertive),
    };
    let label = [Some(toast.title.clone()), toast.about.clone()].into_iter().flatten().collect::<Vec<_>>().join(". ");
    let words = column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .gap(2.)
        .items_stretch()
        .child(text(toast.title.clone()).font_weight(500).line_height(19.5).text_wrap(true))
        .when_some(toast.about.clone(), |view, about| view.child(muted(about, 13.).line_height(18.2).text_wrap(true)));
    let undo = toast.undo.clone().map(|undo| {
        plain("Annuler")
            .h(24.)
            .px(8.)
            .shrink_0()
            .rounded(4.)
            .items_center()
            .bg(TEXT)
            .text_color(BACKGROUND)
            .hover(|s| s.bg(fade(TEXT, 0.9)))
            .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Outside))
            .child(text("Annuler").text_size(12.).font_weight(500))
            .on_click(with!([toasts] move || {
                // Once, even clicked again while it leaves.
                if toasts.all.with_untracked(|all| all.iter().any(|shown| shown.id == id && !shown.leaving)) {
                    toasts.leave(id);
                    undo();
                }
            }))
    });
    let (runtime, toasts) = (cx.runtime(), toasts.clone());
    let content = row()
        .w_full()
        .shrink_0()
        .p(16.)
        .gap(6.)
        .items_center()
        .on_mount(move |node| {
            if let Some(size) = node.observe_size() {
                node.retain(runtime.effect(move || {
                    let height = size.get().1;
                    if height > 0. {
                        toasts.change(id, |shown| shown.height = height + 2. * BORDER_WIDTH);
                    }
                }));
            }
        })
        .child(icon(symbol, 16., TEXT).mr(4.))
        .child(words)
        .when_some(undo, |view, undo| view.child(undo.ml(6.)));
    column()
        .absolute()
        .left(0.)
        .w_full()
        .items_stretch()
        .rounded(8.)
        .bg(BACKGROUND)
        .border(BORDER_WIDTH)
        .border_color(EDGE)
        .shadow(BoxShadow {
            color: fade(SHADOW, 0.1),
            offset: Transform { x: 0., y: 4. },
            blur_radius: 12.,
            spread: 0.,
        })
        .text_size(13.)
        .role(role)
        .live(live)
        .accessible_label(label)
        .reactive_style(style)
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_is_at_the_bottom_and_the_others_above_it() {
        let heights = [54., 90., 54.];
        assert_eq!([0, 1, 2].map(|at| bottom(&heights, at)), [160., 62., 0.]);
        assert_eq!((total(&heights), total(&[])), (214., 0.));
    }
}
