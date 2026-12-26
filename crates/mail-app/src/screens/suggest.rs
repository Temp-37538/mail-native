//! The addresses offered under a field of people while a few letters are typed.
use crate::{
    app::{App, Peek},
    menu::surface,
    ui::*,
    with,
};
use mail_data::{Person, accounts::suggest, text::is_address};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use zgx::{
    compose::{NodeHandle, prelude::*},
    input::{EventContext, EventPhase, InputEvent, Key},
    reactive::Signal,
};

const MOST: usize = 8;
/// The address keeps its place beside the longest name.
const LONGEST_NAME: f32 = 180.;

/// Splits what is typed in the addresses done with, and the one under way.
fn split(line: &str) -> (&str, &str) {
    line.split_at(line.rfind([',', ';']).map_or(0, |at| at + 1))
}

/// `line` with the address under way made whole, ready for another.
fn completed(line: &str, address: &str) -> String {
    match split(line).0 {
        "" => format!("{address}, "),
        done => format!("{done} {address}, "),
    }
}

/// Which one Enter takes. None when the address typed is whole, unless one was
/// gone to with the arrows: another could look like it.
fn marked(typed: &str, at: Option<usize>, count: usize) -> Option<usize> {
    let first = (!is_address(typed)).then_some(0);
    at.or(first).filter(|_| count > 0).map(|at| at.min(count - 1))
}

/// What is offered, and which one Enter takes.
#[derive(Clone)]
pub struct Suggestions {
    app: App,
    line: Signal<String>,
    /// Nothing is offered until something is typed, nor once one is taken.
    wanted: Signal<bool>,
    /// Where the arrows went.
    at: Signal<Option<usize>>,
    field: Rc<RefCell<Option<NodeHandle>>>,
}

impl Suggestions {
    pub fn new(app: &App, line: &Signal<String>, cx: &mut Context) -> Self {
        let (wanted, at) = (cx.state(false), cx.state(None));
        let first = Cell::new(true);
        cx.retain(cx.runtime().effect(with!([line, wanted, at] move || {
            line.with(|_| ());
            if !first.replace(false) {
                at.set(None);
                wanted.set(true);
            }
        })));
        Self { app: app.clone(), line: line.clone(), wanted, at, field: Rc::default() }
    }

    /// Follows the signals it reads.
    fn found(&self) -> Vec<Person> {
        if !self.wanted.get() {
            return Vec::new();
        }
        let line = self.line.get();
        let typed = split(&line).1.trim();
        let found = self.app.people.with(|all| suggest(all, typed, MOST).into_iter().cloned().collect::<Vec<_>>());
        // Already whole: there is nothing to add.
        if found.iter().any(|person| person.address.eq_ignore_ascii_case(typed)) { Vec::new() } else { found }
    }

    /// Follows the signals it reads.
    fn marked(&self, count: usize) -> Option<usize> {
        marked(split(&self.line.get()).1.trim(), self.at.get(), count)
    }

    fn take(&self, person: &Person) {
        let whole = completed(&self.line.get_untracked(), &person.address);
        let end = whole.len();
        self.line.set(whole);
        self.wanted.set(false);
        if let Some(field) = &*self.field.borrow() {
            field.focus();
            field.set_selection(end, end);
        }
    }

    /// The field, whose keys choose among what is offered.
    pub fn field(&self, field: View) -> View {
        let all = self.clone();
        let keys = move |event: &mut EventContext| {
            // Typing goes on elsewhere: they would hide what is there.
            if matches!(event.event, InputEvent::Blur) {
                all.wanted.set(false);
            }
            let InputEvent::KeyDown { key, modifiers, .. } = &event.event else { return };
            if event.phase != EventPhase::Capture || modifiers.control {
                return;
            }
            let found = all.app.runtime.untracked(|| all.found());
            let at = all.app.runtime.untracked(|| all.marked(found.len()));
            match (key, found.len()) {
                (_, 0) => return,
                (Key::ArrowDown, count) => drop(all.at.set(Some(at.map_or(0, |at| (at + 1) % count)))),
                (Key::ArrowUp, count) => drop(all.at.set(Some((at.unwrap_or(0) + count - 1) % count))),
                (Key::Enter | Key::Tab, _) => match at {
                    Some(at) => all.take(&found[at]),
                    None => return,
                },
                (Key::Escape, _) => drop(all.wanted.set(false)),
                _ => return,
            }
            event.prevent_default();
            event.stop_propagation();
        };
        let kept = self.field.clone();
        filling(row().items_center().child(field.on_mount(move |node| *kept.borrow_mut() = Some(node))).on_event(keys))
    }

    /// The list of them, to place under the field.
    pub fn list(&self) -> View {
        let all = self.clone();
        switch_or_none(with!([all] move || all.found()), move |found, _| {
            let count = found.len();
            let one = |(at, person): (usize, &Person)| {
                let chosen = with!([all] move || all.marked(count) == Some(at));
                let name = if person.name.is_empty() { &person.address } else { &person.name };
                plain(format!("{name}, {}", person.address))
                    .w_full()
                    .h(34.)
                    .px(10.)
                    .gap(10.)
                    .rounded(6.)
                    .items_center()
                    .justify_start()
                    .hover(|s| s.bg(RAISED))
                    .reactive_style(move || Styles::new().bg(if chosen() { RAISED_MORE } else { rgba(0) }))
                    .child(text(name.clone()).font_weight(500).truncate().max_w(LONGEST_NAME).shrink_0())
                    .when(!person.name.is_empty(), |view| {
                        view.child(filling(text(person.address.clone()).text_color(FAINT).truncate()))
                    })
                    .on_click(with!([all, person] move || all.take(&person)))
            };
            (!found.is_empty()).then(|| {
                surface(column().w(440.).p(5.).items_stretch())
                    .children(found.iter().enumerate().map(one).collect::<Vec<_>>())
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trial::Trial;

    #[test]
    fn the_longest_name_leaves_its_address_in_sight() {
        let here = Trial::new();
        let address = "contact@courrier.example";
        here.app.people.set(vec![Person { name: "Marie Durand ".repeat(30), address: address.into() }]);
        let app = here.app.clone();
        let line = app.runtime.signal(String::new());
        // Typed once the field is there.
        here.app.tasks.spawn(with!([line] async move {
            zgx::timer::sleep(std::time::Duration::from_millis(10)).await;
            line.set("mar".into());
        }));
        let list = component(move |cx| Suggestions::new(&app, &line, cx).list());
        let texts = here.laid_out(600., list);
        let (_, place) = texts.iter().find(|(text, _)| text == address).expect("proposée");
        assert!(place.width > 140. && place.x + place.width <= 440., "{place:?}");
    }

    #[test]
    fn a_whole_address_is_not_replaced() {
        assert_eq!((marked("lé", None, 3), marked("lé", Some(5), 3)), (Some(0), Some(2)));
        assert_eq!((marked("lea@c.co", None, 3), marked("lea@c.co", Some(1), 3)), (None, Some(1)));
        assert_eq!(marked("lé", None, 0), None);
    }

    #[test]
    fn the_address_under_way_is_the_last_one() {
        assert_eq!(split("lé"), ("", "lé"));
        assert_eq!(split("a@b.example, lé"), ("a@b.example,", " lé"));
        assert_eq!(completed("lé", "lea@c.example"), "lea@c.example, ");
        assert_eq!(completed("a@b.example; lé", "lea@c.example"), "a@b.example; lea@c.example, ");
    }
}
