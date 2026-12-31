//! The look: its colours, its typeface, its small parts.
use crate::{
    motion::{QUICK, follow, on_hover, opening},
    with,
};
use mail_data::Service;
use std::{cell::RefCell, collections::HashMap, f32::consts::FRAC_PI_2, rc::Rc, sync::Arc, time::Duration};
use zgx::{
    compose::{ScrollbarStyle, prelude::*},
    reactive::Signal,
    scene::Color,
    semantics::{Live, Role},
    theme::mix,
};

const fn gray(level: u8) -> Color {
    Color(level, level, level, 255)
}

pub const BACKGROUND: Color = crate::sheet::BACKGROUND;
pub const CARD: Color = gray(34);
pub const RAISED: Color = gray(44);
pub const RAISED_MORE: Color = gray(58);
const SWITCH_OFF: Color = gray(94);
/// Between the lines of a form.
pub const LINE: Color = gray(42);
/// Between the parts of the window.
pub const BORDER: Color = gray(50);
/// Between two mails of the list, and between two days.
pub const BETWEEN: Color = gray(70);
/// Around what can be pressed or typed in, and what lies over the rest.
pub const EDGE: Color = gray(70);
pub const TEXT: Color = gray(237);
pub const MUTED: Color = gray(166);
pub const FAINT: Color = gray(138);
pub const PRIMARY: Color = gray(255);
pub const PRIMARY_HOVER: Color = gray(208);
pub const ON_PRIMARY: Color = gray(0);
pub const DANGER: Color = Color(248, 113, 113, 255);
pub const SHADOW: Color = Color(0, 0, 0, 255);

/// By its own name: an Inter of this PC would come before ours.
pub const SANS: &str = "Inter Mail";

macro_rules! icons {
    ($($name:ident = $file:literal),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon { $($name),* }
        impl Icon {
            /// As it is written in a page.
            pub fn drawn(self) -> &'static str {
                match self { $(Icon::$name => include_str!(concat!("../assets/icons/", $file, ".svg"))),* }
            }
        }
    };
}

icons! {
    Light = "sun", Dark = "moon",
    Agents = "sparkles", History = "history", Image = "image", Power = "power", Window = "app-window",
    Alert = "circle-alert", Archive = "archive", Back = "archive-restore", Bell = "bell", Bold = "bold", Circle = "circle", List = "list", Numbers = "list-ordered", Block = "thumbs-down", Clip = "paperclip", Copy = "copy", Cut = "scissors", Paste = "clipboard-paste", SelectAll = "text-select", Person = "user-search",
    Done = "circle-check", Down = "chevron-down", Download = "download",
    Draft = "file-pen-line", Failed = "octagon-x", Folder = "folder", Forward = "forward", Inbox = "inbox",
    Keyboard = "keyboard", Mail = "mail", MailOpen = "mail-open", Next = "chevron-right", Pencil = "pencil", Refresh = "refresh-cw", Reply = "reply", ReplyAll = "reply-all",
    Search = "search", Send = "send", Settings = "settings", Spam = "folder-x", Star = "star", Trash = "trash", Undo = "undo-2", More = "ellipsis", Unblock = "user-check", Write = "square-pen", X = "x",
}

fn drawing(icon: Icon, filled: bool) -> Arc<SvgData> {
    thread_local!(static DRAWINGS: RefCell<HashMap<(Icon, bool), Arc<SvgData>>> = RefCell::default());
    DRAWINGS.with_borrow_mut(|drawings| {
        let make = || {
            // Finer than drawn, for the strokes of Inter.
            let source = icon.drawn();
            let mut source = source.replace("stroke-width=\"2\"", "stroke-width=\"1.75\"");
            if filled {
                source = source.replace("fill=\"none\"", "fill=\"currentColor\"");
            }
            Arc::new(SvgData::new(source.into_bytes()).expect("bundled icon").current_color())
        };
        drawings.entry((icon, filled)).or_insert_with(make).clone()
    })
}

pub fn icon(icon: Icon, size: f32, color: Color) -> View {
    svg("", drawing(icon, false)).size(size, size).shrink_0().text_color(color)
}

/// An icon in the colour of the text around it.
pub fn icon_plain(icon: Icon, size: f32) -> View {
    svg("", drawing(icon, false)).size(size, size).shrink_0()
}

pub fn icon_filled(icon: Icon, size: f32, color: Color) -> View {
    svg("", drawing(icon, true)).size(size, size).shrink_0().text_color(color)
}

pub fn fade(color: Color, alpha: f32) -> Color {
    Color(color.0, color.1, color.2, (alpha * 255.).round() as u8)
}

/// `9 600`, with a space that never wraps.
pub fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    out
}

/// `96 Ko` or `2,4 Mo`
pub fn weight(bytes: u64) -> String {
    match bytes {
        1_000_000.. => format!("{:.1}\u{a0}Mo", bytes as f64 / 1e6).replace('.', ","),
        _ => format!("{}\u{a0}Ko", bytes.div_ceil(1_000)),
    }
}

pub fn muted(content: impl Into<String>, size: f32) -> View {
    text(content.into()).text_size(size).text_color(MUTED)
}

/// Takes the room left in its row, and no more.
pub fn filling(view: View) -> View {
    view.flex_grow(1.).flex_basis(0.).min_w(0.)
}

/// A button bare of zgx's own padding and background, under the pointer too.
/// It leaves the keyboard where it is: the keys go on working after a click.
pub fn plain(label: impl Into<String>) -> View {
    button()
        .accessible_label(label.into())
        .focus_on_press(false)
        .p(0.)
        .bg(rgba(0))
        .cursor(Cursor::Pointer)
        // Neither changes by itself: zgx would paint its own grey over the colour.
        .hover(|s| s)
        .active(|s| s)
        .focus(|s| s.stroke(2., fade(PRIMARY, 0.7), StrokeAlign::Inside))
}

/// Gives a field the keyboard as it shows, over the first control a dialog
/// would choose, with its caret where asked.
pub fn focused(field: View, caret: usize, cx: &mut Context) -> View {
    let tasks = cx.tasks();
    field.on_mount(move |field| {
        tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(30)).await;
            field.focus();
            field.set_selection(caret, caret);
        });
    })
}

/// A thin scrollbar along the edge of what scrolls.
pub fn edge_bar() -> ScrollbarStyle {
    ScrollbarStyle {
        platform: Some(false),
        thickness: Some(6.),
        strip: Some(10.),
        side: Some(2.),
        ends: Some(2.),
        active_color: Some(true),
        hint: Some(Rc::new(|| true)),
        ..Default::default()
    }
}

/// A view whose background goes from one colour to the other under the pointer.
pub fn tinted(view: View, rest: Color, over: Color) -> View {
    on_hover(view, move |part| Styles::new().bg(mix(rest, over, part)))
}

fn worded(symbol: Option<Icon>, label: &str) -> View {
    plain(label)
        .h(34.)
        .px(14.)
        .gap(8.)
        .shrink_0()
        .rounded(8.)
        .items_center()
        .justify_center()
        .when_some(symbol, |view, symbol| view.child(icon_plain(symbol, 15.)))
        .child(text(label.to_owned()).text_size(13.).font_weight(500))
}

pub fn primary(symbol: Option<Icon>, label: &str) -> View {
    tinted(worded(symbol, label).text_color(ON_PRIMARY), PRIMARY, PRIMARY_HOVER)
}

/// The mark of who keeps a mailbox: with that of Claude Code, the one touch of
/// colour of the app, so that it tells at a glance where a mail is from.
pub fn service_mark(service: Service, size: f32) -> View {
    brand(if service == Service::Google { 0 } else { 1 }, size)
}

pub fn claude_code_mark(size: f32) -> View {
    brand(2, size)
}

fn brand(at: usize, size: f32) -> View {
    thread_local!(static MARKS: [Arc<SvgData>; 3] = [
        include_bytes!("../assets/services/gmail.svg").as_slice(),
        include_bytes!("../assets/services/microsoft.svg").as_slice(),
        include_bytes!("../assets/services/claude-code.svg").as_slice(),
    ].map(|bytes| Arc::new(SvgData::new(bytes.to_vec()).expect("bundled mark"))));
    svg("", MARKS.with(|marks| marks[at].clone())).size(size, size).shrink_0()
}

/// The letter of an account, in a circle.
pub fn mark(letter: &str, size: f32) -> View {
    row()
        .size(size, size)
        .shrink_0()
        .rounded(size / 2.)
        .items_center()
        .justify_center()
        .border_1()
        .border_color(EDGE)
        .child(text(letter.to_owned()).text_size(size * 0.5).font_weight(600).text_color(MUTED))
}

/// The first letter of who wrote, else that of their address.
pub fn initial(name: &str, address: &str) -> String {
    let letter = [name, address].into_iter().flat_map(str::chars).find(|c| c.is_alphanumeric());
    letter.map(|letter| letter.to_uppercase().to_string()).unwrap_or_default()
}

/// Who wrote, as a letter in a grey circle.
pub fn badge(letter: String, size: f32) -> View {
    row()
        .size(size, size)
        .shrink_0()
        .rounded(size / 2.)
        .items_center()
        .justify_center()
        .bg(RAISED)
        .child(text(letter).text_size(size * 0.42).font_weight(600).text_color(MUTED))
}

/// A button that stands back: only its words, until the pointer comes.
pub fn quiet(symbol: Option<Icon>, label: &str) -> View {
    tinted(worded(symbol, label), fade(RAISED, 0.), RAISED)
}

/// A square button with an icon, named by its tooltip. Its click is given here:
/// what is added after a tooltip goes to the tooltip, not to the button.
pub fn icon_button(symbol: View, label: &str, hint: &str, click: impl FnMut() + 'static) -> View {
    square_button(symbol, 32., label, hint, click)
}

pub fn square_button(symbol: View, side: f32, label: &str, hint: &str, click: impl FnMut() + 'static) -> View {
    let view =
        plain(label).size(side, side).shrink_0().rounded(side / 4.).items_center().justify_center().child(symbol);
    tinted(view, fade(RAISED, 0.), RAISED).on_click(click).tooltip(hint)
}

/// What is on or off. `on` answers nothing when it is some of both.
pub fn toggle(
    label: &str,
    on: impl Fn() -> Option<bool> + Clone + 'static,
    able: impl Fn() -> bool + Clone + 'static,
    click: impl Fn() + 'static,
) -> View {
    let label = label.to_owned();
    component(move |cx| {
        let target = with!([on] move || match on() {
            Some(true) => 1.,
            Some(false) => 0.,
            None => 0.5,
        });
        let start = cx.runtime().untracked(&target);
        let part = follow(cx, start, QUICK, target);
        let knob = div().size(14., 14.).rounded(7.).reactive_style(with!([part] move || {
            // Always black: from grey, it would be lost in its track half way.
            Styles::new().bg(ON_PRIMARY).translate(14. * part.get(), 0.)
        }));
        let checked = with!([on] move || on() == Some(true));
        let strength = with!([able] move || if able() { 1. } else { 0.4 });
        let start = cx.runtime().untracked(&strength);
        let strength = follow(cx, start, QUICK, strength);
        plain(label)
            .role(Role::Switch)
            .checked_when(checked)
            .size(34., 20.)
            .p(3.)
            .shrink_0()
            .rounded(10.)
            .items_center()
            .justify_start()
            .reactive_style(move || Styles::new().bg(mix(SWITCH_OFF, PRIMARY, part.get())).opacity(strength.get()))
            .child(knob)
            .on_click(move || {
                if able() {
                    click();
                }
            })
    })
}

/// The arrow of what unfolds.
pub fn folding(open: impl Fn() -> bool + 'static) -> View {
    component(move |cx| {
        let runtime = cx.runtime();
        let start = if runtime.untracked(&open) { 1. } else { 0. };
        let part = follow(cx, start, QUICK, move || if open() { 1. } else { 0. });
        let turned = move || Styles::new().rotate(FRAC_PI_2 * part.get());
        row().shrink_0().child(icon(Icon::Next, 15., FAINT)).reactive_style(turned)
    })
}

/// The keys of a shortcut.
pub fn keys(label: &str) -> View {
    text(label.to_owned()).px(6.).shrink_0().rounded(4.).bg(RAISED).text_size(11.).line_height(18.).text_color(MUTED)
}

/// A field drawn by what holds it.
pub fn bare_field(field: View) -> View {
    field.p(0.).bg(rgba(0)).border(0.).focus(|s| s.border(0.).stroke(0., rgba(0), StrokeAlign::Inside))
}

/// Why what was asked cannot be done, next to where it was.
pub fn problem(why: &Signal<Option<String>>) -> View {
    switch_or_none(with!([why] move || why.get()), |why, _| {
        why.map(|why| text(why).text_size(13.).text_color(DANGER).text_wrap(true).live(Live::Assertive))
    })
}

/// Nothing to show, and why.
pub fn empty(symbol: Icon, title: &str, hint: &str) -> View {
    column()
        .w_full()
        .h_full()
        .px(24.)
        .items_center()
        .justify_center()
        .child(icon(symbol, 36., FAINT).mb(16.))
        .child(text(title.to_owned()).text_size(15.).font_weight(500).line_height(24.))
        .child(muted(hint, 13.).line_height(20.).text_wrap(true).text_align(TextAlign::Center))
}

/// The width and the height of the window, for what follows them.
#[derive(Clone)]
pub struct WindowSize(pub Signal<(f32, f32)>);

/// A dialog that shows while `shown` holds. `closed` hears the person leave it.
pub fn dialog(
    label: &str,
    width: f32,
    cx: &mut Context,
    shown: impl Fn() -> bool + 'static,
    closed: impl Fn() + 'static,
    content: View,
) -> View {
    let open = cx.state(false);
    let runtime = cx.runtime();
    cx.retain(runtime.effect(with!([open] move || {
        open.set(shown());
    })));
    let style = opening(cx, &open);
    modal(label, open)
        .reactive_style(style)
        // A field that wants the keyboard takes it itself.
        .autofocus(false)
        .on_dismiss(closed)
        .w(width)
        .p(0.)
        .bg(BACKGROUND)
        .rounded(12.)
        .border_1()
        .border_color(EDGE)
        .overflow_hidden()
        .child(content.w_full().text_color(TEXT).font_family(SANS).text_size(14.))
}

pub fn on_or_off(on: &Signal<bool>) -> impl Fn() + 'static {
    with!([on] move || { on.update(|on| *on = !*on); })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_in_french() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(9_600), "9\u{a0}600");
        assert_eq!(weight(74_000), "74\u{a0}Ko");
        assert_eq!(weight(1), "1\u{a0}Ko");
        assert_eq!(weight(2_410_000), "2,4\u{a0}Mo");
    }

    #[test]
    fn whoever_wrote_has_a_letter() {
        assert_eq!(initial("« élodie »", "x@y.example"), "É");
        assert_eq!(initial("🎉", "contact@y.example"), "C");
        assert_eq!(initial("", ""), "");
    }

    #[test]
    fn every_icon_draws() {
        for symbol in [Icon::Inbox, Icon::Star, Icon::Archive, Icon::Write, Icon::Keyboard, Icon::Done] {
            drawing(symbol, false);
            drawing(symbol, true);
        }
    }

    #[test]
    fn a_button_with_a_tooltip_hears_the_mouse() {
        use std::cell::Cell;
        use zgx::{
            compose::TaskRunner,
            frame::FrameClock,
            input::{InputEvent, PointerButton},
            task::LocalExecutor,
            widgets::Ui,
        };
        let clicks = Rc::new(Cell::new(0));
        let click = with!([clicks] move || clicks.set(clicks.get() + 1));
        let mut ui = Ui::new(100., 100.);
        let tasks = TaskRunner::from_executor(Rc::new(RefCell::new(LocalExecutor::new())));
        let button = icon_button(div().size(17., 17.), "Archiver", "Archiver (E)", click);
        ui.mount(provide(tasks, provide(FrameClock::new(), button)));
        ui.prepare_frame();
        let (x, y, button) = (16., 16., PointerButton::Primary);
        for event in [
            InputEvent::PointerMove { x, y },
            InputEvent::PointerDown { x, y, button },
            InputEvent::PointerUp { x, y, button },
        ] {
            ui.dispatch(event);
            ui.prepare_frame();
        }
        assert_eq!(clicks.get(), 1);
    }
}
