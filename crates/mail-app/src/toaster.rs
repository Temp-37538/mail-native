//! Short messages in the corner of the window: the latest in front, the others
//! behind it until the pointer comes and spreads them.
use crate::{
    app::App,
    motion::{follow, watch_pointer},
    ui::*,
    with,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use zgx::{
    compose::prelude::*,
    reactive::{Runtime, Signal},
    scene::{BoxShadow, Transform},
    semantics::{Live, Role},
};

const WIDTH: f32 = 356.;
const GAP: f32 = 14.;
const BORDER_WIDTH: f32 = 1.;
/// From the edges of the window.
const MARGIN: f32 = 24.;
/// The others wait behind, out of sight.
const VISIBLE: usize = 3;
/// How tall one is before it is measured: one line.
const ONE_LINE: f32 = 58.;
const MOVE: Duration = Duration::from_millis(400);
const LEAVE: Duration = Duration::from_millis(200);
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
    since: Instant,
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
    /// The pointer is on them: they spread, and their time stops.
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
        let shown = Shown { id, toast: Rc::new(toast), since: Instant::now(), height: ONE_LINE, leaving: false };
        self.all.update(|all| all.push(shown));
        let toasts = self.clone();
        app.tasks.spawn(async move {
            while !left.is_zero() {
                zgx::timer::sleep(TICK).await;
                if !toasts.held.with_untracked(|held| *held) {
                    left = left.saturating_sub(TICK);
                }
            }
            toasts.leave(id);
            zgx::timer::sleep(LEAVE).await;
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

    fn change(&self, id: u64, change: impl FnOnce(&mut Shown)) {
        self.all.update(|all| {
            if let Some(shown) = all.iter_mut().find(|shown| shown.id == id) {
                change(shown);
            }
        });
    }
}

/// Where a message stands among those that stay.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// 0 for the one in front.
    rank: usize,
    /// How far up its bottom is.
    bottom: f32,
    height: f32,
}

/// `heights` from the oldest to the latest.
fn place(heights: &[f32], at: usize, spread: bool) -> Place {
    let newer = &heights[at + 1..];
    let rank = newer.len();
    match spread {
        true => Place { rank, bottom: newer.iter().map(|height| height + GAP).sum(), height: heights[at] },
        // As tall as the one in front, and a gap above it.
        false => Place { rank, bottom: rank as f32 * GAP, height: *newer.last().unwrap_or(&heights[at]) },
    }
}

fn total(heights: &[f32], spread: bool) -> f32 {
    match (heights.len(), spread) {
        (0, _) => 0.,
        (count, true) => heights.iter().sum::<f32>() + (count - 1) as f32 * GAP,
        (count, false) => heights[count - 1] + (count.min(VISIBLE) - 1) as f32 * GAP,
    }
}

pub fn host(app: &App) -> View {
    let toasts = app.toasts.clone();
    let heights = with!([toasts] move || {
        toasts.all.with(|all| all.iter().filter(|shown| !shown.leaving).map(|shown| shown.height).collect::<Vec<_>>())
    });
    let room = with!([toasts] move || Styles::new().h(total(&heights(), toasts.held.get())));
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
    let Some(Shown { toast, since, .. }) =
        toasts.all.with_untracked(|all| all.iter().find(|shown| shown.id == id).cloned())
    else {
        return div();
    };
    let leaving =
        with!([toasts] move || toasts.all.with(|all| all.iter().any(|shown| shown.id == id && shown.leaving)));
    // One that leaves keeps the place it had.
    let kept = Cell::new(Place { rank: 0, bottom: 0., height: ONE_LINE });
    let place = Rc::new(with!([toasts] move || {
        let spread = toasts.held.get();
        toasts.all.with(|all| {
            let staying: Vec<_> = all.iter().filter(|shown| !shown.leaving).collect();
            if let Some(at) = staying.iter().position(|shown| shown.id == id) {
                let heights: Vec<f32> = staying.iter().map(|shown| shown.height).collect();
                kept.set(place(&heights, at, spread));
            }
        });
        kept.get()
    }));
    let (first, spread) = (cx.runtime().untracked(|| place()), toasts.held.clone());
    let behind = move |place: Place, spread: bool| if spread { 0. } else { place.rank as f32 };
    let bottom = follow(cx, first.bottom, MOVE, with!([place] move || place().bottom));
    let height = follow(cx, first.height, MOVE, with!([place] move || place().height));
    let depth = follow(cx, first.rank as f32, MOVE, with!([place] move || behind(place(), spread.get())));
    // Of those behind, only the edge shows.
    let words_style = with!([depth] move || Styles::new().opacity((1. - depth.get()).clamp(0., 1.)));
    let hidden = move || if place().rank < VISIBLE { 0. } else { 1. };
    let hidden = follow(cx, 0., MOVE, hidden);
    // It rises from under the window's edge, once.
    let start = if since.elapsed() < MOVE { 0. } else { 1. };
    let entered = follow(cx, start, MOVE, || 1.);
    let left = follow(cx, 0., LEAVE, move || if leaving() { 1. } else { 0. });
    let style = move || {
        let (entered, left) = (entered.get(), left.get());
        Styles::new()
            .h(height.get())
            .bottom(bottom.get() - (ONE_LINE + MARGIN) * (1. - entered) - ONE_LINE * left)
            .scale(1. - 0.05 * depth.get())
            .opacity(entered * (1. - left) * (1. - hidden.get()))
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
        .reactive_style(words_style)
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
        .overflow_hidden()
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
    fn the_latest_is_in_front_and_the_others_peek_above_it() {
        let heights = [54., 90., 54.];
        let places = |spread| {
            [0, 1, 2].map(|at| place(&heights, at, spread)).map(|place| (place.rank, place.bottom, place.height))
        };
        assert_eq!(places(false), [(2, 28., 54.), (1, 14., 54.), (0, 0., 54.)]);
        assert_eq!(places(true), [(2, 172., 54.), (1, 68., 90.), (0, 0., 54.)]);
        assert_eq!((total(&heights, false), total(&heights, true)), (82., 226.));
        assert_eq!(total(&[], true), 0.);
    }
}
