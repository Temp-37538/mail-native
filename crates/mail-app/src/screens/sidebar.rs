//! The folders, and the way to write.
use crate::{
    app::{App, Link},
    clock,
    ui::*,
    with,
};
use mail_data::{Place, Role};
use zgx::{compose::prelude::*, scene::Insets};

const WIDTH: f32 = 208.;

const PLACES: [Place; 7] = [
    Place::Folder(Role::Inbox),
    Place::Starred,
    Place::Folder(Role::Drafts),
    Place::Folder(Role::Sent),
    Place::Folder(Role::Archive),
    Place::Folder(Role::Spam),
    Place::Folder(Role::Trash),
];

pub fn place_name(place: Place) -> &'static str {
    match place {
        Place::Folder(role) => role_name(role),
        Place::Starred => "Suivis",
        Place::Everywhere => "Résultats",
    }
}

pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Inbox => "Réception",
        Role::Drafts => "Brouillons",
        Role::Sent => "Envoyés",
        Role::Archive => "Archives",
        Role::Spam => "Indésirables",
        Role::Trash => "Corbeille",
    }
}

pub fn place_icon(place: Place) -> Icon {
    match place {
        Place::Folder(Role::Inbox) => Icon::Inbox,
        Place::Folder(Role::Drafts) => Icon::Draft,
        Place::Folder(Role::Sent) => Icon::Send,
        Place::Folder(Role::Archive) => Icon::Archive,
        Place::Folder(Role::Spam) => Icon::Alert,
        Place::Folder(Role::Trash) => Icon::Trash,
        Place::Starred => Icon::Star,
        Place::Everywhere => Icon::Search,
    }
}

pub fn sidebar(app: &App) -> View {
    let write = primary(Some(Icon::Write), "Nouveau mail").on_click(with!([app] move || app.write()));
    let help = plain("Raccourcis clavier")
        .w_full()
        .h(32.)
        .px(10.)
        .gap(10.)
        .rounded(8.)
        .items_center()
        .justify_start()
        .text_color(MUTED)
        .hover(|s| s.bg(RAISED))
        .child(icon_plain(Icon::Keyboard, 16.))
        .child(filling(text("Raccourcis").text_size(13.)))
        .child(keys("?"))
        .on_click(with!([app] move || { app.help.set(true); }));
    column()
        .w(WIDTH)
        .h_full()
        .shrink_0()
        .px(10.)
        .pt(12.)
        .pb(12.)
        .gap(2.)
        .items_stretch()
        .bg(BACKGROUND)
        .border_edges(Insets { right: 1., ..Default::default() })
        .border_color(BORDER)
        .child(write.mb(14.))
        .children(PLACES.map(|place| existing(app, place)))
        .child(div().flex_grow(1.))
        .child(help)
        .child(account(app))
        .child(state(app))
}

/// Whose mails these are, and the way to leave.
fn account(app: &App) -> View {
    plain("Compte")
        .w_full()
        .h(32.)
        .px(10.)
        .rounded(8.)
        .items_center()
        .justify_start()
        .hover(|s| s.bg(RAISED))
        .child(filling(muted(app.owner.address.clone(), 12.).truncate()))
        .on_click(with!([app] move || { app.account.set(true); }))
}

/// Whether what is shown is what the server has.
fn state(app: &App) -> View {
    let words = with!([app] move || match (app.waiting.get(), app.link.get()) {
        (_, Link::Failed(_)) => "Réception arrêtée".to_owned(),
        (0, Link::Offline) => "Hors ligne".to_owned(),
        (count, Link::Offline) => format!("Hors ligne, {count} en attente"),
        (0, Link::Starting) => "Réception…".to_owned(),
        (0, Link::UpToDate(at)) => format!("À jour à {}", clock::time(at)),
        _ => "Envoi…".to_owned(),
    });
    row()
        .w_full()
        .h(24.)
        .pl(10.)
        .items_center()
        .child(filling(text_signal(words).text_size(12.).text_color(FAINT)))
        .child(
            icon_button(icon(Icon::Refresh, 13., MUTED), "Recevoir", "Recevoir les nouveaux mails (F5)")
                .size(24., 24.)
                .on_click(with!([app] move || app.exchange(true))),
        )
}

/// The folders every mailbox has, and of the others those of this one.
fn existing(app: &App, place: Place) -> View {
    let shown = with!([app] move || match place {
        Place::Folder(role @ (Role::Archive | Role::Spam)) => app.has(role),
        _ => true,
    });
    switch_or_none(shown, with!([app] move |shown, _| shown.then(|| link(&app, place)))).w_full().shrink_0()
}

fn link(app: &App, place: Place) -> View {
    let current = with!([app] move || app.listed() == place);
    // The mails to read, or those to finish.
    let count = with!([app] move || {
        let Place::Folder(role) = place else { return 0 };
        app.folders.with(|folders| {
            folders.iter().find(|folder| folder.role == role).map_or(0, |folder| match role {
                Role::Inbox => folder.unread,
                Role::Drafts => folder.total,
                _ => 0,
            })
        })
    });
    let count = switch_or_none(count, |count, _| {
        (count > 0).then(|| text(thousands(count)).text_size(12.).font_weight(500).text_color(MUTED))
    });
    plain(place_name(place))
        .w_full()
        .h(32.)
        .px(10.)
        .gap(10.)
        .rounded(8.)
        .items_center()
        .justify_start()
        .hover(|s| s.bg(RAISED))
        .reactive_style(with!([current] move || match current() {
            true => Styles::new().bg(RAISED).text_color(TEXT).font_weight(500),
            false => Styles::new().text_color(MUTED),
        }))
        .selected_when(current)
        .child(icon_plain(place_icon(place), 16.))
        .child(filling(text(place_name(place)).text_size(13.)))
        .child(count)
        .on_click(with!([app] move || app.go(place)))
}
