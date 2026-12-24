//! The mails of a folder or of a search, under the search field.
use super::sidebar::{place_icon, place_name, role_name};
use crate::{
    app::{App, Peek},
    clock,
    ui::*,
    with,
};
use mail_data::{Place, Role, Summary};
use std::{cell::Cell, sync::Arc};
use zgx::{compose::prelude::*, scene::Insets, semantics::Role as Semantic};

const WIDTH: f32 = 372.;
const HEIGHT: f32 = 82.;

pub fn list(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // What is typed or filtered is listed at once.
        let first = Cell::new(true);
        cx.retain(app.runtime.effect(with!([app] move || {
            app.query.with(|_| ());
            app.unread_only.get();
            if !first.replace(false) {
                app.runtime.untracked(|| app.relist());
            }
        })));
        let content = switch(
            // The last one, for what an empty list says.
            with!([app] move || (app.loaded.get(), app.items.with(Vec::is_empty), app.starting())),
            with!([app] move |(loaded, none, _), _| match (loaded, none) {
                (false, _) => div(),
                (true, true) => nothing(&app),
                (true, false) => mails(&app),
            }),
        );
        column()
            .w(WIDTH)
            .h_full()
            .shrink_0()
            .items_stretch()
            .border_edges(Insets { right: 1., ..Default::default() })
            .border_color(BORDER)
            .child(search_field(&app))
            .child(title(&app))
            .child(content.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.))
    })
}

fn search_field(app: &App) -> View {
    const LABEL: &str = "Rechercher dans tous les mails";
    let field = text_input(LABEL, app.query.clone())
        .placeholder(LABEL)
        .placeholder_color(FAINT)
        .apply(bare_field)
        .text_size(13.)
        .on_mount(with!([app] move |node| *app.search.borrow_mut() = Some(node)));
    let end = switch(
        with!([app] move || app.query.with(String::is_empty)),
        with!([app] move |empty, _| match empty {
            true => keys("Ctrl K"),
            false => plain("Effacer la recherche")
                .size(20., 20.)
                .items_center()
                .justify_center()
                .child(icon(Icon::X, 14., MUTED))
                .on_click(with!([app] move || app.clear_search())),
        }),
    );
    row()
        .h(34.)
        .mx(12.)
        .mt(12.)
        .px(10.)
        .gap(8.)
        .shrink_0()
        .items_center()
        .rounded(8.)
        .bg(CARD)
        .border_1()
        .border_color(EDGE)
        .child(icon(Icon::Search, 15., FAINT))
        .child(filling(field))
        .child(end.shrink_0())
}

/// What is listed, how many or of which account, and the unread filter.
fn title(app: &App) -> View {
    let count = with!([app] move || {
        let only = app.only.get().filter(|_| app.listed() != Place::Everywhere);
        match (app.lines.iter().find(|line| Some(line.number) == only), app.items.with(Vec::len)) {
            (Some(line), _) => line.owner.address.clone(),
            (None, 1) => "1 mail".to_owned(),
            (None, count) => format!("{} mails", thousands(count)),
        }
    });
    let on = with!([app] move || app.unread_only.get());
    let filter = plain("Non lus")
        .h(26.)
        .px(10.)
        .shrink_0()
        .rounded(13.)
        .items_center()
        .border_1()
        .reactive_style(with!([on] move || match on() {
            true => Styles::new().bg(PRIMARY).border_color(PRIMARY).text_color(ON_PRIMARY),
            false => Styles::new().border_color(EDGE).text_color(MUTED),
        }))
        .pressed_when(on)
        .child(text("Non lus").text_size(12.).font_weight(500))
        .on_click(on_or_off(&app.unread_only));
    row()
        .w_full()
        .h(52.)
        .px(16.)
        .gap(8.)
        .shrink_0()
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(BORDER)
        .child(text_signal(with!([app] move || place_name(app.listed()).to_owned())).text_size(15.).font_weight(600))
        .child(filling(text_signal(count).text_size(12.).text_color(FAINT).truncate()))
        .child(filter)
}

fn nothing(app: &App) -> View {
    app.runtime.untracked(|| match (app.listed(), app.unread_only.get()) {
        (Place::Everywhere, _) => empty(Icon::Search, "Aucun résultat", "Essaie avec un autre mot."),
        (_, true) => empty(Icon::MailOpen, "Tout est lu", "Il n'y a aucun mail non lu ici."),
        _ if app.starting() => {
            empty(Icon::Inbox, "Réception des mails", "La première fois peut prendre quelques minutes.")
        }
        (place, false) => empty(place_icon(place), "Aucun mail", "Ce dossier est vide."),
    })
}

fn mails(app: &App) -> View {
    virtual_list(
        app.offset.clone(),
        HEIGHT,
        6,
        with!([app] move || app.items.with(Vec::len)),
        // A mail that changes is another line.
        with!([app] move |at| {
            let mixed = app.several() && (app.only.get().is_none() || app.listed() == Place::Everywhere);
            app.items.with(|items| items.get(at).cloned()).map(|mail| (mail, mixed))
        }),
        with!([app] move |_, mail: Option<(Arc<Summary>, bool)>, _| {
            mail.map_or_else(div, |(mail, mixed)| line(&app, &mail, mixed))
        }),
    )
    .on_mount(with!([app] move |node| *app.list.borrow_mut() = Some(node)))
    .scrollbar_style(edge_bar())
    .role(Semantic::ListBox)
    .accessible_label("Mails")
    .w_full()
    .flex_grow(1.)
    .flex_basis(0.)
}

/// Who a line is about: those written here are about whom they go to.
fn who(mail: &Summary) -> String {
    match mail.folder {
        Role::Drafts | Role::Sent if mail.to.trim().is_empty() => "Sans destinataire".into(),
        Role::Drafts | Role::Sent => format!("À : {}", mail.to),
        _ => mail.from.name.clone(),
    }
}

pub fn subject(subject: &str) -> &str {
    if subject.trim().is_empty() { "(sans objet)" } else { subject }
}

/// `mixed`: the mails of several accounts are listed, and each says its own.
fn line(app: &App, mail: &Summary, mixed: bool) -> View {
    let id = mail.id.clone();
    let selected = with!([app, id] move || app.selected.with(|now| now.as_ref() == Some(&id)));
    let strong = if mail.seen { 400 } else { 600 };
    let found = app.runtime.untracked(|| app.listed()) == Place::Everywhere;
    // The mail open is the one bright mark among the lines.
    let bar = with!([selected] move || match selected() {
        true => Styles::new().bg(PRIMARY),
        false => Styles::new(),
    });
    let bar = div().absolute().left(0.).top(0.).w(2.).h(HEIGHT - 1.).reactive_style(bar);
    let dot = div().size(7., 7.).shrink_0().rounded(3.5).when(!mail.seen, |view| view.bg(PRIMARY));
    let top = row()
        .w_full()
        .gap(6.)
        .items_center()
        .child(filling(text(who(mail)).text_size(13.5).font_weight(strong).truncate()))
        .when(mail.attached, |view| view.child(icon(Icon::Clip, 13., FAINT)))
        .when(mail.starred, |view| view.child(icon_filled(Icon::Star, 13., TEXT)))
        .child(text(clock::short(mail.date)).text_size(12.).text_color(FAINT).shrink_0());
    let middle = row()
        .w_full()
        .gap(6.)
        .items_center()
        .child(filling(
            text(subject(&mail.subject))
                .text_size(13.)
                .font_weight(if mail.seen { 400 } else { 500 })
                .text_color(if mail.seen { MUTED } else { TEXT })
                .truncate(),
        ))
        .when(found, |view| view.child(text(role_name(mail.folder)).text_size(11.).text_color(FAINT).shrink_0()));
    let words = column().gap(4.).items_stretch().child(top).child(middle).child(
        row()
            .w_full()
            .h(16.)
            .gap(6.)
            .items_center()
            .child(filling(text(mail.preview.clone()).text_size(12.5).text_color(FAINT).truncate()))
            .when(mixed, |view| view.child(mark(&app.mark(mail.id.account), 16.))),
    );
    row()
        .w_full()
        .h(HEIGHT)
        .pl(10.)
        .pr(16.)
        .gap(8.)
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(LINE)
        .cursor(Cursor::Pointer)
        .role(Semantic::ListBoxOption)
        .focusable(false)
        .accessible_label(format!("{}, {}", who(mail), subject(&mail.subject)))
        .hover(|s| s.bg(CARD))
        .reactive_style(with!([selected] move || match selected() {
            true => Styles::new().bg(RAISED),
            false => Styles::new(),
        }))
        .selected_when(selected)
        .relative()
        .child(bar)
        .child(dot)
        .child(filling(words))
        .on_click(with!([app] move || {
            app.leave_search();
            if app.selected.get_untracked().as_ref() != Some(&id) {
                app.open(&id);
            }
        }))
}
