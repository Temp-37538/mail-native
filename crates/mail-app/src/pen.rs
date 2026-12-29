//! What a text area needs to write with a layout: bold, and lists. zgx has the
//! text, its caret and its history; this follows it with the parts in bold, and
//! has the keys and buttons that change them.
use crate::{ui::*, with};
use mail_data::rich::{BULLET, Bold, Marker};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    rc::Rc,
};
use zgx::{
    compose::{NodeHandle, prelude::*},
    input::{EventContext, InputEvent, Key, Modifiers},
    reactive::Signal,
    widgets::{EditorHandle, LineSpans, SpanStyle},
};

pub const WEIGHT: u16 = 600;

/// A text with its bold parts and what is selected, from where to where.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub text: String,
    pub bold: Bold,
    pub caret: (usize, usize),
}

impl Page {
    /// Puts words in the place of a part. The caret stays where it was in the
    /// rest, after them if they come where it is.
    pub fn put(&mut self, part: Range<usize>, words: &str, on: bool) {
        self.text.replace_range(part.clone(), words);
        self.bold.replaced(part.clone(), words.len(), on);
        let moved = |at: usize| match at {
            at if at >= part.end => at - part.len() + words.len(),
            at if at > part.start => part.start + words.len(),
            at => at,
        };
        self.caret = (moved(self.caret.0), moved(self.caret.1));
    }

    fn selected(&self) -> Range<usize> {
        self.caret.0.min(self.caret.1)..self.caret.0.max(self.caret.1)
    }

    /// The line that holds this place.
    fn line(&self, at: usize) -> Range<usize> {
        let start = self.text[..at].rfind('\n').map_or(0, |end| end + 1);
        let end = self.text[at..].find('\n').map_or(self.text.len(), |len| at + len);
        start..end
    }

    /// The marker of the line that holds the caret, alone, and that line.
    fn item(&self) -> Option<(Marker, usize, Range<usize>)> {
        let line = self.line(self.caret.1);
        let (marker, len) = Marker::of(&self.text[line.clone()])?;
        (self.selected().is_empty() && self.caret.1 >= line.start + len).then_some((marker, len, line))
    }

    /// Enter in a list: its next line, or its end when the line is empty.
    fn entered(mut self) -> Option<Self> {
        let (marker, len, line) = self.item()?;
        if self.text[line.start + len..line.end].trim().is_empty() {
            self.put(line, "", false);
            return Some(self);
        }
        let at = self.caret.1;
        let on = self.bold.goes_on(&self.text[..at]);
        self.put(at..at, &format!("\n{}", marker.next().text()), on);
        self.number_from(self.line(self.caret.1).end + 1, marker.next());
        Some(self)
    }

    /// Has the lines that follow in the same list count on.
    fn number_from(&mut self, mut at: usize, mut last: Marker) {
        while at <= self.text.len() {
            let line = self.line(at);
            let Some((Marker::Number(_), len)) = Marker::of(&self.text[line.clone()]) else { return };
            last = last.next();
            if last == Marker::Bullet {
                return;
            }
            let on = self.bold.has(line.start);
            self.put(line.start..line.start + len, &last.text(), on);
            at = self.line(line.start).end + 1;
        }
    }

    /// A dash and a space begin a list.
    fn spaced(mut self) -> Option<Self> {
        let line = self.line(self.caret.1);
        let typed = line.start..self.caret.1;
        if !self.selected().is_empty() || !["-", "*"].contains(&&self.text[typed.clone()]) {
            return None;
        }
        self.put(typed, BULLET, false);
        Some(self)
    }

    /// Erasing at the start of a line of a list takes its marker off whole.
    fn erased(mut self) -> Option<Self> {
        let (_, len, line) = self.item()?;
        if self.caret.1 != line.start + len {
            return None;
        }
        self.put(line.start..line.start + len, "", false);
        Some(self)
    }

    /// Makes the lines selected a list of this kind, or no list if they are one.
    fn listed(mut self, kind: Marker) -> Self {
        let selected = self.selected();
        let mut starts = Vec::new();
        let mut at = selected.start;
        loop {
            let line = self.line(at);
            starts.push(line.start);
            at = line.end + 1;
            // Not the line the selection only reaches.
            if at >= selected.end {
                break;
            }
        }
        if starts.len() > 1 {
            starts.retain(|start| !self.text[self.line(*start)].trim().is_empty());
        }
        let marker = |page: &Self, start: usize| Marker::of(&page.text[page.line(start)]);
        let is_one = starts.iter().all(|start| marker(&self, *start).is_some_and(|(one, _)| one.is_like(kind)));
        let mut markers = Vec::new();
        let mut next = kind;
        for _ in &starts {
            markers.push(next);
            next = next.next();
        }
        // From the last one: those before do not move.
        for (start, new) in starts.into_iter().zip(markers).rev() {
            let len = marker(&self, start).map_or(0, |(_, len)| len);
            let words = if is_one { String::new() } else { new.text() };
            self.put(start..start + len, &words, false);
        }
        self
    }
}

/// What changed from one text to the other: the part that went, and the length
/// of what took its place. The caret tells which of two same letters was typed.
fn difference(before: &str, now: &str, caret: usize) -> (Range<usize>, usize) {
    let (old, new) = (before.as_bytes(), now.as_bytes());
    let shortest = old.len().min(new.len());
    let mut start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let mut end = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
    if start + end > shortest {
        end = (now.len() - caret.min(now.len())).clamp(shortest - start, end);
        start = shortest - end;
    }
    while !before.is_char_boundary(start) || !now.is_char_boundary(start) {
        start -= 1;
    }
    while !before.is_char_boundary(old.len() - end) || !now.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    (start..old.len() - end, new.len() - end - start)
}

fn print(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// A change of the bold parts alone, which the history of zgx does not know.
struct Turned {
    /// The text it was made in.
    print: u64,
    before: Bold,
    after: Bold,
}

struct State {
    text: Signal<String>,
    bold: Signal<Bold>,
    node: RefCell<Option<NodeHandle>>,
    /// The text that `bold` is about, and where its lines begin.
    known: RefCell<(String, Vec<usize>)>,
    caret: Signal<(usize, usize)>,
    /// What was asked for the next words, with nothing selected.
    next: Signal<Option<bool>>,
    /// The bold parts of each text there was, for when it comes back.
    past: RefCell<HashMap<u64, Bold>>,
    /// Where the caret was around each change made here at once: zgx puts it
    /// at the edge of what changed.
    carets: RefCell<HashMap<u64, (usize, usize)>>,
    /// The text is about to come back to one it was, or go again.
    stepping: Cell<bool>,
    turned: RefCell<Vec<Turned>>,
    returned: RefCell<Vec<Turned>>,
}

#[derive(Clone)]
pub struct Pen(Rc<State>);

fn lines(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect()
}

impl Pen {
    pub fn new(text: &Signal<String>, bold: &Signal<Bold>, cx: &mut Context) -> Self {
        let start = text.with_untracked(Clone::clone);
        let known = RefCell::new((start.clone(), lines(&start)));
        let pen = Self(Rc::new(State {
            text: text.clone(),
            bold: bold.clone(),
            node: RefCell::default(),
            known,
            caret: cx.state((0, 0)),
            next: cx.state(None),
            past: RefCell::default(),
            carets: RefCell::default(),
            stepping: Cell::new(false),
            turned: RefCell::default(),
            returned: RefCell::default(),
        }));
        let runtime = cx.runtime();
        cx.retain(runtime.effect(with!([pen, runtime] move || {
            let now = pen.0.text.get();
            runtime.untracked(|| pen.follow(now));
        })));
        pen
    }

    /// The text area itself, for its holder to size.
    pub fn area(&self, label: &str) -> View {
        let pen = self;
        text_area(label, self.0.text.clone())
            .span_highlighter(with!([pen] move |line, number| (pen.spans(line, number as usize), number + 1)))
            .on_mount(with!([pen] move |node| pen.mounted(node)))
            .on_event(with!([pen] move |event| pen.key(event)))
    }

    fn mounted(&self, node: NodeHandle) {
        if let Some(editor) = node.editor() {
            let state = Rc::downgrade(&self.0);
            editor.on_caret(move |caret| {
                let Some(state) = state.upgrade() else { return };
                let now = (caret.anchor, caret.focus);
                if state.caret.with_untracked(|before| *before != now) {
                    state.next.set(None);
                    state.caret.set(now);
                }
            });
        }
        self.0.node.replace(Some(node));
    }

    fn editor(&self) -> Option<EditorHandle> {
        self.0.node.borrow().as_ref()?.editor()
    }

    /// The bold parts of a line. zgx gives what the line before answered: with
    /// one more each time, that is its number.
    fn spans(&self, line: &str, number: usize) -> LineSpans {
        let known = self.0.known.borrow();
        let Some(start) = known.1.get(number).copied() else { return Vec::new() };
        if known.0.get(start..start + line.len()) != Some(line) {
            return Vec::new();
        }
        let bold = self.0.bold.with_untracked(|bold| bold.within(start..start + line.len()));
        bold.parts().iter().map(|part| (part.clone(), SpanStyle::default().weight(WEIGHT))).collect()
    }

    fn page(&self) -> Page {
        let (text, bold) = (self.0.text.with_untracked(Clone::clone), self.0.bold.with_untracked(Clone::clone));
        let caret = self.editor().map_or((text.len(), text.len()), |editor| editor.selection());
        Page { text, bold, caret }
    }

    /// The text changed: its bold parts go with it.
    fn follow(&self, now: String) {
        let state = &self.0;
        let stepping = state.stepping.take();
        if state.known.borrow().0 == now {
            return;
        }
        let mut bold = state.bold.with_untracked(Clone::clone);
        let past = stepping.then(|| state.past.borrow().get(&print(&now)).cloned()).flatten();
        {
            let before = &state.known.borrow().0;
            state.past.borrow_mut().insert(print(before), bold.clone());
            match past {
                Some(past) => bold = past,
                None => {
                    let caret = self.editor().map_or(now.len(), |editor| editor.selection().1);
                    let (part, len) = difference(before, &now, caret);
                    let as_there = match part.is_empty() {
                        true => bold.goes_on(&before[..part.start]),
                        false => bold.has(part.start),
                    };
                    let on = state.next.with_untracked(|next| next.unwrap_or(as_there));
                    bold.replaced(part, len, on);
                }
            }
        }
        state.next.set(None);
        self.know(now, bold);
    }

    fn know(&self, text: String, bold: Bold) {
        let state = &self.0;
        let lines = lines(&text);
        state.known.replace((text, lines));
        if state.bold.with_untracked(|before| *before != bold) {
            state.bold.set(bold);
            if let Some(editor) = self.editor() {
                editor.rehighlight();
            }
        }
    }

    /// Puts this page in the place of what is written, as one thing to undo.
    pub fn put(&self, page: Page) {
        let state = &self.0;
        let Page { text, bold, caret } = page;
        let before = state.text.with_untracked(Clone::clone);
        if text == before {
            return;
        }
        {
            let mut past = state.past.borrow_mut();
            past.insert(print(&before), state.bold.with_untracked(Clone::clone));
            past.insert(print(&text), bold.clone());
            let mut carets = state.carets.borrow_mut();
            carets.insert(print(&before), self.page().caret);
            carets.insert(print(&text), caret);
        }
        let (part, len) = difference(&before, &text, text.len());
        let words = text[part.start..part.start + len].to_owned();
        // Known first: there is nothing left to follow.
        self.know(text.clone(), bold);
        match self.editor() {
            Some(editor) => {
                editor.replace_text(part, &words);
                editor.set_selection(caret.0, caret.1);
            }
            None => drop(state.text.set(text)),
        }
    }

    /// Changes what is written, if this has something to change.
    pub fn change(&self, how: impl FnOnce(Page) -> Option<Page>) -> bool {
        let changed = how(self.page());
        let is_changed = changed.is_some();
        if let Some(page) = changed {
            self.put(page);
        }
        is_changed
    }

    fn key(&self, event: &mut EventContext) {
        let InputEvent::KeyDown { key, modifiers, .. } = &event.event else { return };
        let Modifiers { shift, control, alt, meta } = *modifiers;
        if alt || meta {
            return;
        }
        let is_done = match key {
            Key::Character(letter) if control => match (letter.to_lowercase().as_str(), shift) {
                ("b", false) => {
                    self.turn();
                    true
                }
                ("z", false) => {
                    self.step(true);
                    true
                }
                ("z", true) | ("y", false) => {
                    self.step(false);
                    true
                }
                _ => false,
            },
            _ if control || shift => false,
            Key::Enter => self.change(Page::entered),
            Key::Space => self.change(Page::spaced),
            Key::Backspace => self.change(Page::erased),
            _ => false,
        };
        if is_done {
            event.prevent_default();
            event.stop_propagation();
        }
    }

    /// Bold, or no longer: what is selected, else what comes next.
    fn turn(&self) {
        let state = &self.0;
        let Page { text, mut bold, caret } = self.page();
        let part = caret.0.min(caret.1)..caret.0.max(caret.1);
        if part.is_empty() {
            let now = state.next.with_untracked(|next| next.unwrap_or_else(|| bold.goes_on(&text[..part.start])));
            state.next.set(Some(!now));
            return;
        }
        let before = bold.clone();
        bold.set(part.clone(), !bold.covers(&text, part));
        state.returned.borrow_mut().clear();
        state.turned.borrow_mut().push(Turned { print: print(&text), before, after: bold.clone() });
        self.know(text, bold);
    }

    /// Takes the last change back, or makes it again.
    fn step(&self, back: bool) {
        let state = &self.0;
        let text = state.text.with_untracked(Clone::clone);
        let (from, to) = if back { (&state.turned, &state.returned) } else { (&state.returned, &state.turned) };
        let here = print(&text);
        let is_here = |one: &mut Turned| {
            let now = if back { &one.after } else { &one.before };
            one.print == here && state.bold.with_untracked(|bold| bold == now)
        };
        let last = from.borrow_mut().pop_if(is_here);
        if let Some(turned) = last {
            self.know(text, if back { turned.before.clone() } else { turned.after.clone() });
            to.borrow_mut().push(turned);
            return;
        }
        let Some(editor) = self.editor() else { return };
        state.stepping.set(true);
        if !(if back { editor.undo() } else { editor.redo() }) {
            state.stepping.set(false);
            return;
        }
        let there = state.text.with_untracked(|text| state.carets.borrow().get(&print(text)).copied());
        if let Some((from, to)) = there {
            editor.set_selection(from, to);
        }
    }

    /// What the buttons do comes back to the text.
    fn press(&self, act: impl FnOnce(&Self)) {
        act(self);
        if let Some(node) = &*self.0.node.borrow() {
            node.focus();
        }
    }

    fn is_bold(&self) -> bool {
        let state = &self.0;
        let (from, to) = state.caret.get();
        let next = state.next.get();
        state.bold.with(|bold| {
            let known = state.known.borrow();
            let part = from.min(to)..from.max(to);
            let Some(before) = known.0.get(..part.start) else { return false };
            match part.is_empty() {
                true => next.unwrap_or_else(|| bold.goes_on(before)),
                false => known.0.get(part.clone()).is_some() && bold.covers(&known.0, part),
            }
        })
    }

    pub fn buttons(&self) -> View {
        let pen = self;
        let list = |symbol, label: &'static str, hint: &'static str, kind: Marker| {
            let click = with!([pen] move || {
                pen.press(|pen| {
                    pen.change(|page| Some(page.listed(kind)));
                });
            });
            icon_button(icon(symbol, 16., MUTED), label, hint, click)
        };
        let is_bold = with!([pen] move || pen.is_bold());
        let bold = switch(
            is_bold,
            with!([pen] move |on, _| {
                let symbol = icon(Icon::Bold, 16., if on { TEXT } else { MUTED });
                let button = icon_button(symbol, "Gras", "Gras (Ctrl B)", with!([pen] move || pen.press(Self::turn)));
                row().rounded(8.).when(on, |view| view.bg(RAISED)).child(button)
            }),
        );
        row()
            .gap(2.)
            .shrink_0()
            .items_center()
            .child(bold)
            .child(list(Icon::List, "Liste à puces", "Liste à puces (tiret puis espace)", Marker::Bullet))
            .child(list(Icon::Numbers, "Liste numérotée", "Liste numérotée (1. puis espace)", Marker::Number(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zgx::{compose::TaskRunner, frame::FrameClock, task::LocalExecutor, widgets::Ui};

    /// `|` is the caret.
    fn page(text: &str) -> Page {
        let at = text.find('|').unwrap();
        Page { text: text.replace('|', ""), bold: Bold::default(), caret: (at, at) }
    }

    fn shown(page: Page) -> String {
        let mut text = page.text;
        text.insert(page.caret.1, '|');
        text
    }

    #[test]
    fn enter_goes_on_with_a_list_or_ends_it() {
        let entered = |text| page(text).entered().map(shown);
        assert_eq!(entered("• lait|").unwrap(), "• lait\n• |");
        assert_eq!(entered("• la|it\nfin").unwrap(), "• la\n• |it\nfin");
        assert_eq!(entered("• lait\n• |\nfin").unwrap(), "• lait\n|\nfin");
        assert_eq!(entered("1. a|\n2. b\n3. c\n\n4. d").unwrap(), "1. a\n2. |\n3. b\n4. c\n\n4. d");
        assert_eq!(entered("9. a|\n10. b").unwrap(), "9. a\n10. |\n11. b");
        for text in ["lait|", "|• lait", "|"] {
            assert_eq!(entered(text), None, "{text}");
        }
    }

    #[test]
    fn a_dash_begins_a_list_and_erasing_ends_it() {
        assert_eq!(page("a\n-|").spaced().map(shown).unwrap(), "a\n• |");
        assert_eq!(page("a -|").spaced(), None);
        assert_eq!(page("a\n• |b").erased().map(shown).unwrap(), "a\n|b");
        assert_eq!(page("a\n• b|").erased(), None);
    }

    #[test]
    fn the_buttons_make_a_list_of_the_lines_selected() {
        let listed = |text: &str, from, kind| {
            let mut page = page(text);
            page.caret.0 = from;
            page.listed(kind)
        };
        assert_eq!(shown(listed("|", 0, Marker::Bullet)), "• |");
        assert_eq!(shown(listed("a\nb|", 2, Marker::Number(1))), "a\n1. b|");
        let all = listed("un\n\ndeux\ntrois|", 0, Marker::Number(1));
        assert_eq!(all.text, "1. un\n\n2. deux\n3. trois");
        assert_eq!(all.caret, (3, all.text.len()));
        let other = Page { caret: (0, all.text.len()), ..all }.listed(Marker::Bullet);
        assert_eq!(other.text, "• un\n\n• deux\n• trois");
        assert_eq!(Page { caret: (0, other.text.len()), ..other }.listed(Marker::Bullet).text, "un\n\ndeux\ntrois");
        // The last line is only reached.
        assert_eq!(listed("a\nb\n|c", 0, Marker::Bullet).text, "• a\n• b\nc");
    }

    #[test]
    fn what_changed_is_found() {
        assert_eq!(difference("abc", "abxc", 3), (2..2, 1));
        assert_eq!(difference("aa", "aaa", 2), (1..1, 1));
        assert_eq!(difference("aa", "aaa", 3), (2..2, 1));
        assert_eq!(difference("aaa", "aa", 1), (1..2, 0));
        assert_eq!(difference("é", "è", 2), (0..2, 2));
        assert_eq!(difference("a", "", 0), (0..1, 0));
    }

    /// A text area with the keyboard.
    struct Desk {
        ui: Ui,
        pen: Pen,
    }

    impl Desk {
        fn new(text: &str) -> Self {
            let mut ui = Ui::new(400., 300.);
            let (text, bold) = (ui.runtime.signal(text.to_owned()), ui.runtime.signal(Bold::default()));
            let made: Rc<RefCell<Option<Pen>>> = Rc::default();
            let view = component(with!([made] move |cx| {
                let pen = Pen::new(&text, &bold, cx);
                made.replace(Some(pen.clone()));
                column().w(400.).h(300.).child(pen.area("Texte").w(400.).h(200.))
            }));
            let tasks = TaskRunner::from_executor(Rc::new(RefCell::new(LocalExecutor::new())));
            ui.mount(provide(tasks, provide(FrameClock::new(), view)));
            ui.prepare_frame();
            let pen = made.take().unwrap();
            pen.0.node.borrow().as_ref().unwrap().focus();
            Self { ui, pen }
        }

        fn key(&mut self, key: Key, control: bool) {
            let modifiers = Modifiers { control, ..Default::default() };
            self.ui.dispatch(InputEvent::KeyDown { key, modifiers, repeat: false });
            self.ui.prepare_frame();
        }

        fn ctrl(&mut self, letter: &str) {
            self.key(Key::Character(letter.into()), true);
        }

        fn write(&mut self, text: &str) {
            for letter in text.chars() {
                match letter {
                    '\n' => self.key(Key::Enter, false),
                    letter => {
                        let space =
                            InputEvent::KeyDown { key: Key::Space, modifiers: Modifiers::default(), repeat: false };
                        if letter != ' ' || !self.ui.dispatch(space).default_prevented {
                            self.ui.dispatch(InputEvent::Text(letter.into()));
                        }
                    }
                }
                self.ui.prepare_frame();
            }
        }

        fn select(&mut self, from: usize, to: usize) {
            self.pen.editor().unwrap().set_selection(from, to);
            self.ui.prepare_frame();
        }

        /// The text, its bold parts between stars.
        fn read(&self) -> String {
            let Page { mut text, bold, .. } = self.pen.page();
            for part in bold.parts().iter().rev() {
                text.insert(part.end, '*');
                text.insert(part.start, '*');
            }
            text
        }
    }

    #[test]
    fn bold_is_typed_and_goes_on_until_it_is_off() {
        let mut desk = Desk::new("");
        desk.write("Un ");
        desk.ctrl("b");
        assert!(desk.pen.is_bold());
        desk.write("deux");
        assert!(desk.pen.is_bold());
        desk.ctrl("b");
        desk.write(" trois");
        assert_eq!(desk.read(), "Un *deux* trois");
        // Typed before, it moves; inside, it grows.
        desk.select(0, 0);
        desk.write("Et ");
        desk.select(8, 8);
        desk.write("x");
        assert_eq!(desk.read(), "Et Un *dexux* trois");
        let line = desk.pen.spans("Et Un dexux trois", 0);
        assert_eq!(line.into_iter().map(|(part, _)| part).collect::<Vec<_>>(), vec![6..11]);
    }

    #[test]
    fn bold_is_taken_back_with_the_rest() {
        let mut desk = Desk::new("Un deux");
        desk.select(3, 7);
        desk.ctrl("b");
        assert_eq!(desk.read(), "Un *deux*");
        desk.ctrl("z");
        assert_eq!(desk.read(), "Un deux");
        desk.ctrl("y");
        assert_eq!(desk.read(), "Un *deux*");
        // Erased, then back, with its bold.
        desk.key(Key::Backspace, false);
        assert_eq!(desk.read(), "Un ");
        desk.ctrl("z");
        assert_eq!(desk.read(), "Un *deux*");
        desk.ctrl("z");
        assert_eq!(desk.read(), "Un deux");
    }

    #[test]
    fn a_list_is_typed_and_taken_back() {
        let mut desk = Desk::new("");
        desk.write("- lait\npain\n\nfin");
        assert_eq!(desk.read(), "• lait\n• pain\nfin");
        let mut desk = Desk::new("1. a\n2. b");
        desk.select(8, 9);
        desk.ctrl("b");
        desk.select(4, 4);
        desk.write("\n");
        assert_eq!(desk.read(), "1. a\n2. \n3. *b*");
        desk.ctrl("z");
        assert_eq!(desk.read(), "1. a\n2. *b*");
        desk.write("\nx");
        assert_eq!(desk.pen.page().text, "1. a\n2. x\n3. b");
    }
}
