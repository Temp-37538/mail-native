//! The menus of a right click. zgx places them, gives them the keys and closes
//! them; what they look like, and their French, are here.
use crate::{motion::follow, ui::*, with};
use std::{cell::RefCell, rc::Rc, time::Duration};
use zgx::{
    compose::{NodeHandle, menu, menu_item, prelude::*},
    platform::PlatformService,
    reactive::Signal,
};

const WIDTH: f32 = 264.;

pub enum Item {
    Entry {
        symbol: Box<View>,
        label: String,
        /// The keys that do the same.
        keys: &'static str,
        run: Rc<dyn Fn()>,
    },
    /// Between two groups.
    Rule,
}

pub fn entry(symbol: Icon, label: impl Into<String>, keys: &'static str, run: impl Fn() + 'static) -> Item {
    Item::Entry { symbol: Box::new(icon(symbol, 15., MUTED)), label: label.into(), keys, run: Rc::new(run) }
}

/// Opens a menu where the view is right-clicked. No item, no menu: the click
/// goes on to what is around.
pub fn on_right_click(view: View, items: impl Fn() -> Vec<Item> + 'static) -> View {
    view.context_menu(move |_| {
        let items = items();
        if items.is_empty() { Vec::new() } else { vec![panel(items, || true)] }
    })
    .context_menu_style(bare(Styles::new()))
}

/// A menu that opens under what is pressed.
pub fn under(label: &str, open: Signal<bool>, anchor: View, items: Vec<Item>) -> View {
    bare(menu(label, open.clone(), anchor)).child(panel(items, move || open.get()))
}

/// The panel is drawn inside zgx's own, which cannot move.
fn bare<T: Styled>(view: T) -> T {
    view.w(WIDTH).p(0.).bg(rgba(0)).border(0.).shadow_none()
}

fn panel(items: Vec<Item>, open: impl Fn() -> bool + 'static) -> View {
    component(move |cx| {
        let part = follow(cx, 0., Duration::from_millis(110), move || if open() { 1. } else { 0. });
        let style = move || {
            let part = part.get();
            Styles::new().opacity(part).scale(0.96 + 0.04 * part).transform_origin(0., 0.)
        };
        surface(column().w_full().p(5.).items_stretch())
            .reactive_style(style)
            .children(items.into_iter().map(drawn).collect::<Vec<_>>())
    })
}

/// What lies over the rest: menus, suggestions.
pub fn surface(view: View) -> View {
    view.bg(CARD).rounded(10.).border_1().border_color(EDGE).text_color(TEXT).font_family(SANS).text_size(13.)
}

fn drawn(item: Item) -> View {
    let Item::Entry { symbol, label, keys, run } = item else {
        return div().h(1.).mx(6.).my(5.).shrink_0().bg(BORDER);
    };
    menu_item(label.clone())
        .h(30.)
        .px(9.)
        .py(0.)
        .m(0.)
        .gap(10.)
        .rounded(6.)
        .items_center()
        .cursor(Cursor::Pointer)
        .hover(|s| s.bg(RAISED_MORE))
        .focus(|s| s.bg(RAISED_MORE).border(0.))
        .child(*symbol)
        .child(filling(text(label).truncate()))
        .when(!keys.is_empty(), |view| view.child(text(keys).text_size(11.5).text_color(FAINT).shrink_0()))
        .on_click(move || run())
}

/// The menu of a field: zgx's own is in English.
pub fn editing(field: View) -> View {
    component(move |cx| {
        let platform = cx.try_service::<PlatformService>();
        let node: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
        let field = field.on_mount(with!([node] move |mounted| *node.borrow_mut() = Some(mounted)));
        on_right_click(field, move || {
            let Some((editor, ui)) =
                node.borrow().as_ref().and_then(|node| Some((node.editor()?, Rc::new(node.ui()?))))
            else {
                return Vec::new();
            };
            let Some(platform) = platform.clone() else { return Vec::new() };
            let mut items = Vec::new();
            // The letters of a password never leave it: there is nothing to copy.
            if !editor.copy().is_empty() {
                items.push(entry(
                    Icon::Cut,
                    "Couper",
                    "Ctrl X",
                    with!([editor, ui, platform] move || {
                        editor.cut_to_clipboard(&ui, &platform);
                    }),
                ));
                items.push(entry(
                    Icon::Copy,
                    "Copier",
                    "Ctrl C",
                    with!([editor, ui, platform] move || {
                        editor.copy_to_clipboard(&ui, &platform);
                    }),
                ));
            }
            if let Some(text) = platform.0.clipboard_text().filter(|text| !text.is_empty()) {
                items.push(entry(
                    Icon::Paste,
                    "Coller",
                    "Ctrl V",
                    with!([editor, ui] move || {
                        ui.paste_into(&editor, Some(&text));
                    }),
                ));
            }
            items.push(entry(Icon::SelectAll, "Tout sélectionner", "Ctrl A", move || editor.select_all()));
            items
        })
    })
}
