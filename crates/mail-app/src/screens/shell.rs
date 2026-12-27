//! The window around the parts, and its keys.
use super::{closing, content, list, reader, request, settings, sidebar};
use crate::{
    app::{App, Settings},
    toaster,
    ui::*,
    with,
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use zgx::{
    compose::{NodeHandle, prelude::*},
    input::{InputEvent, Key, Modifiers, PointerButton},
    platform::PlatformService,
};

/// The strip above each part, for the window's own buttons and to move it.
pub const TITLE_BAR: f32 = 32.;
/// The "back" button of a mouse.
const BACK: PointerButton = PointerButton::Other(4);
/// How many mails Page Up and Page Down pass.
const PAGE: isize = 8;

pub fn shell(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        *app.clipboard.borrow_mut() = cx.try_service::<PlatformService>();
        window(&app)
    })
    .w_full()
    .h_full()
}

fn window(app: &App) -> View {
    let root: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
    let keys = with!([app, root] move |event: &mut zgx::input::EventContext| {
        if let InputEvent::PointerDown { button: BACK, .. } = event.event {
            app.go_further_back();
            event.prevent_default();
            event.stop_propagation();
            return;
        }
        let InputEvent::KeyDown { key, modifiers, repeat } = &event.event else { return };
        let typing = root.borrow().as_ref().is_some_and(NodeHandle::editing);
        if key_down(&app, key, *modifiers, *repeat, typing) {
            event.prevent_default();
            event.stop_propagation();
        }
    });
    let parts = row()
        .w_full()
        .h_full()
        .items_stretch()
        .child(sidebar::sidebar(app))
        .child(list::list(app))
        .child(reader::reader(app));
    overlay()
        .w_full()
        .h_full()
        .bg(BACKGROUND)
        .text_color(TEXT)
        .font_family(SANS)
        .text_size(14.)
        .on_mount(move |node| *root.borrow_mut() = Some(node))
        .on_event(keys)
        .takes_unfocused_keys()
        .child(settings::behind(app, parts))
        .child(settings::dialog(app))
        .child(request::dialog(app))
        .child(content::doubt(app))
        .child(content::picture(app))
        .child(list::crowd(app))
        .child(closing::dialog(app))
        .child(toaster::host(app))
}

/// Empty: Windows draws its buttons over it.
pub fn title_strip() -> View {
    div().w_full().h(TITLE_BAR).shrink_0().window_drag()
}

/// Whether the key was one of the app's.
fn key_down(app: &App, key: &Key, modifiers: Modifiers, repeat: bool, typing: bool) -> bool {
    // What is over the rest has its own keys.
    if app.settings.with_untracked(Option::is_some)
        || app.doubt.with_untracked(Option::is_some)
        || app.picture.with_untracked(Option::is_some)
        || app.crowd.with_untracked(Option::is_some)
        || app.closing.with_untracked(Option::is_some)
        || app.request.with_untracked(Option::is_some)
    {
        return false;
    }
    // A letter would leave the mail being written, but for a search.
    let searching = typing && app.searching.get();
    if app.writing.with_untracked(Option::is_some) && !searching {
        let leaves = *key == Key::Escape && !repeat;
        if leaves {
            app.stop_writing();
        }
        return leaves;
    }
    let Modifiers { control, alt, meta, .. } = modifiers;
    if alt || meta {
        return false;
    }
    if control {
        match key {
            Key::Character(letter) if !repeat => match letter.to_lowercase().as_str() {
                "k" | "f" => focus_search(app),
                "n" => app.write(),
                "z" if !typing => app.undo_last(),
                // In a field, it is its text.
                "a" if !typing => app.mark_all(),
                _ => return false,
            },
            _ => return false,
        }
        return true;
    }
    match key {
        Key::Function(5) if !repeat => app.exchange(true),
        Key::ArrowDown => app.step(1),
        Key::ArrowUp => app.step(-1),
        Key::Escape if typing => app.clear_search(),
        Key::Enter if typing => {
            app.leave_search();
            app.open_at(0);
        }
        _ if typing => return false,
        Key::PageDown => app.step(PAGE),
        Key::PageUp => app.step(-PAGE),
        Key::Home => app.open_at(0),
        Key::End => app.open_at(usize::MAX),
        Key::Delete | Key::Backspace => app.with_chosen(App::delete),
        Key::Escape if !repeat => return app.go_back(),
        Key::Character(letter) => return letter_down(app, &letter.to_lowercase(), repeat),
        _ => return false,
    }
    true
}

fn letter_down(app: &App, letter: &str, repeat: bool) -> bool {
    match letter {
        "j" => app.step(1),
        "k" => app.step(-1),
        "e" => app.with_chosen(App::archive),
        // Held down, the others would go back and forth.
        _ if repeat => return false,
        "u" => app.with_chosen(App::toggle_seen),
        "s" => app.with_chosen(App::toggle_star),
        "b" => app.with_current(App::block),
        "z" => app.undo_last(),
        "c" => app.write(),
        "r" => app.with_current(App::reply),
        "a" => app.with_current(App::reply_all),
        "f" => app.with_current(App::forward),
        "m" => app.with_current(App::edit_draft),
        "/" => focus_search(app),
        "?" => {
            app.settings.set(Some(Settings::Keys));
        }
        _ => return false,
    }
    true
}

/// Once the key is done: it would be typed in the field.
fn focus_search(app: &App) {
    let app = app.clone();
    app.tasks.clone().spawn(async move {
        zgx::timer::sleep(Duration::from_millis(10)).await;
        if let Some(field) = &*app.search.borrow() {
            field.focus();
            field.select_all();
        }
    });
}
