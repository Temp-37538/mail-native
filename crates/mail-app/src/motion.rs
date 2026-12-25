//! What moves: numbers that reach their target over a few frames. zgx has no
//! transition of its own in Rust.
use crate::{app::Peek, with};
use std::{cell::Cell, f32::consts::TAU, rc::Rc, time::Duration};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent},
    reactive::Signal,
    theme::Themes,
};

/// How far a move is, slower at the end.
fn eased(part: f32) -> f32 {
    1. - (1. - part) * (1. - part)
}

/// A frame that took longer, building a screen, counts for this much: the
/// move goes on from where it was instead of jumping to its end.
const LONGEST_STEP: Duration = Duration::from_millis(34);

/// Starts at `from`, then follows `target`, each change taking `length`.
/// Goes there at once where the system asks for less motion.
pub fn follow(cx: &mut Context, from: f32, length: Duration, target: impl Fn() -> f32 + 'static) -> Signal<f32> {
    let runtime = cx.runtime();
    let value = cx.state(from);
    let (tasks, frames, themes) = (cx.tasks(), cx.frames(), Themes::of(&runtime));
    let turn = Rc::new(Cell::new(0_u64));
    let effect = runtime.effect(with!([value] move || {
        let (from, to) = (value.get_untracked(), target());
        turn.set(turn.get() + 1);
        if from == to {
            return;
        }
        if themes.system_preferences().reduced_motion {
            value.set(to);
            return;
        }
        let (mine, turn, value, frames) = (turn.get(), turn.clone(), value.clone(), frames.clone());
        tasks.spawn(async move {
            let mut before = frames.next().await.time;
            let mut elapsed = Duration::ZERO;
            while turn.get() == mine {
                let now = frames.next().await.time;
                elapsed += (now - before).min(LONGEST_STEP);
                before = now;
                let part = (elapsed.as_secs_f32() / length.as_secs_f32()).min(1.);
                if turn.get() == mine {
                    value.set(from + (to - from) * eased(part));
                }
                if part == 1. {
                    break;
                }
            }
        });
    }));
    cx.retain(effect);
    value
}

/// How long a colour takes to change under the pointer.
pub const QUICK: Duration = Duration::from_millis(150);

/// Keeps in `over` whether the pointer is on the view.
pub fn watch_pointer(over: Signal<bool>) -> impl FnMut(&mut EventContext) {
    move |event| match event.event {
        InputEvent::PointerEnter => {
            over.set(true);
        }
        InputEvent::PointerLeave => {
            over.set(false);
        }
        _ => {}
    }
}

/// From 0 to 1 while `on` holds, then back.
pub fn while_on(cx: &mut Context, length: Duration, on: &Signal<bool>) -> Signal<f32> {
    let from = if on.get_untracked() { 1. } else { 0. };
    follow(cx, from, length, with!([on] move || if on.get() { 1. } else { 0. }))
}

/// A view whose style goes from `style(0.)` to `style(1.)` under the pointer.
/// It takes the place of any `reactive_style` the view already has.
pub fn on_hover(view: View, style: impl Fn(f32) -> Styles + 'static) -> View {
    component(move |cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, &over);
        view.on_event(watch_pointer(over)).reactive_style(move || style(part.get()))
    })
}

/// A menu or a dialog that opens: it fades in and grows from 95 %.
pub fn opening(cx: &mut Context, open: &Signal<bool>) -> impl Fn() -> Styles + 'static {
    let part = follow(cx, 0., Duration::from_millis(100), with!([open] move || if open.get() { 1. } else { 0. }));
    move || Styles::new().opacity(part.get()).scale(0.95 + 0.05 * part.get())
}

/// How long what unfolds takes.
const UNFOLD: Duration = Duration::from_millis(180);

/// What shows while `open` holds, growing from nothing under what opens it and
/// going back there. Closed, nothing of it is left.
pub fn unfold(open: impl Fn() -> bool + 'static, content: impl Fn() -> View + 'static) -> View {
    component(move |cx| {
        let runtime = cx.runtime();
        let from = if runtime.untracked(&open) { 1. } else { 0. };
        let part = follow(cx, from, UNFOLD, move || if open() { 1. } else { 0. });
        let height = cx.state(0_f32);
        let there = with!([part] move || part.get() > 0.);
        let content = switch_or_none(
            there,
            with!([height] move |there, _| {
                there.then(|| {
                    let (runtime, height) = (runtime.clone(), height.clone());
                    column().w_full().shrink_0().items_stretch().child(content()).on_mount(move |node| {
                        if let Some(size) = node.observe_size() {
                            node.retain(runtime.effect(move || {
                                height.set(size.get().1);
                            }));
                        }
                    })
                })
            }),
        );
        let style = move || match part.get() {
            // As tall as it wants, whatever changes in it.
            1. => Styles::new(),
            part => Styles::new().h(height.get() * part).opacity(part),
        };
        let content = content.flex_col().items_stretch().w_full().shrink_0();
        column().w_full().shrink_0().items_stretch().overflow_hidden().reactive_style(style).child(content)
    })
}

/// How long a turn takes.
const TURN: Duration = Duration::from_millis(900);

/// Turns a view while `on` holds, and ends the turn begun.
pub fn turning(view: View, on: impl Fn() -> bool + 'static) -> View {
    component(move |cx| {
        let runtime = cx.runtime();
        let angle = cx.state(0_f32);
        let on = Rc::new(on);
        let (tasks, frames, themes) = (cx.tasks(), cx.frames(), Themes::of(&runtime));
        let going = Rc::new(Cell::new(false));
        cx.retain(runtime.effect(with!([angle, runtime] move || {
            if !on() || going.get() || themes.system_preferences().reduced_motion {
                return;
            }
            going.set(true);
            let (on, going, angle, frames, runtime) =
                (on.clone(), going.clone(), angle.clone(), frames.clone(), runtime.clone());
            tasks.spawn(async move {
                let mut before = frames.next().await.time;
                let mut part = 0.;
                loop {
                    let now = frames.next().await.time;
                    part += (now - before).min(LONGEST_STEP).as_secs_f32() / TURN.as_secs_f32();
                    before = now;
                    if part >= 1. {
                        if !runtime.untracked(|| on()) {
                            break;
                        }
                        part -= 1.;
                    }
                    angle.set(part * TAU);
                }
                angle.set(0.);
                going.set(false);
            });
        })));
        view.reactive_style(move || Styles::new().rotate(angle.get()))
    })
}

/// A view that comes in as it is mounted, from `rise` lower.
pub fn entering(view: View, length: Duration, rise: f32) -> View {
    component(move |cx| {
        let part = follow(cx, 0., length, || 1.);
        view.reactive_style(move || Styles::new().opacity(part.get()).translate(0., rise * (1. - part.get())))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_starts_and_ends_in_place() {
        assert_eq!((eased(0.), eased(1.)), (0., 1.));
        assert!(eased(0.5) > 0.5);
    }
}
