//! The mail open, and what can be done with it.
use super::{content, list::subject, sidebar::place_icon};
use crate::{app::App, clock, ui::*, with};
use mail_data::{Message, Place, Role};
use std::rc::Rc;
use zgx::{compose::prelude::*, scene::Insets};

/// The widest a line of text is comfortable to read.
const COLUMN: f32 = 720.;

pub fn reader(app: &App) -> View {
    filling(
        switch(
            with!([app] move || {
                let message = app.message.get();
                let place = message.is_none().then(|| app.place.get());
                (message, place)
            }),
            with!([app] move |(message, place), cx| match message {
                Some(message) => open(&app, &message, cx),
                None => {
                    let place = place.unwrap_or(Place::Everywhere);
                    empty(place_icon(place), "Aucun mail ouvert", "Les flèches ↑ et ↓ parcourent la liste.")
                }
            }),
        )
        .flex_col()
        .items_stretch()
        .h_full(),
    )
}

fn open(app: &App, message: &Rc<Message>, cx: &mut Context) -> View {
    let is_draft = message.folder == Role::Drafts;
    let actions = match is_draft {
        true => row().child(primary(Some(Icon::Pencil), "Modifier").on_click(with!([app] move || app.edit_draft()))),
        false => row()
            .gap(8.)
            .child(quiet(Some(Icon::Reply), "Répondre").on_click(with!([app] move || app.reply())))
            .child(quiet(Some(Icon::Forward), "Transférer").on_click(with!([app] move || app.forward()))),
    };
    let head = |view: View| {
        view.child(
            text(subject(&message.subject))
                .heading(1)
                .text_size(22.)
                .font_weight(600)
                .line_height(30.)
                .text_wrap(true)
                .selectable(true),
        )
        .child(people(message))
    };
    if let Some(page) = &message.page {
        app.sheet.show(page, false);
        let bar = toolbar(app, is_draft);
        let (app, message, page) = (app.clone(), message.clone(), page.clone());
        // The text, where nothing can show the page.
        let broken = with!([app] move || app.sheet.broken.get());
        let top = head(column().w_full().px(32.).pt(28.).items_stretch())
            .when(!message.attachments.is_empty(), |view| view.child(content::files(&app, &message)));
        let body = switch(broken, move |broken, cx| match broken {
            false => content::page(&app, &page),
            true => scroll(cx.state(0.))
                .scrollbar_style(edge_bar())
                .w_full()
                .flex_grow(1.)
                .flex_basis(0.)
                .child(content::plain(&message.body).px(32.).pb(48.).max_w(COLUMN)),
        });
        return column()
            .h_full()
            .items_stretch()
            .child(bar)
            .child(top)
            .child(body.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.));
    }
    let content = head(column().w_full().max_w(COLUMN).px(32.).pt(28.).pb(48.).items_stretch())
        .child(content::plain(&message.body))
        .when(!message.attachments.is_empty(), |view| view.child(content::files(app, message).mt(28.)))
        .child(actions.mt(32.));
    let body = scroll(cx.state(0.))
        .scrollbar_style(edge_bar())
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .child(column().w_full().items_center().child(content));
    column().h_full().items_stretch().child(toolbar(app, is_draft)).child(body)
}

fn toolbar(app: &App, is_draft: bool) -> View {
    let put_away = with!([app] move || {
        app.current().is_some_and(|mail| matches!(mail.folder, Role::Archive | Role::Trash | Role::Spam))
    });
    let account = with!([app] move || app.current().map(|mail| mail.id.account));
    let can_archive = with!([app] move || app.has(Role::Archive, account()));
    let archive = switch_or_none(
        move || (put_away(), can_archive()),
        with!([app] move |(away, can_archive): (bool, bool), _| {
            if !away && !can_archive {
                return None;
            }
            let (symbol, label, hint) = match away {
                true => (Icon::Back, "Remettre en réception", "Remettre en réception (E)"),
                false => (Icon::Archive, "Archiver", "Archiver (E)"),
            };
            Some(icon_button(icon(symbol, 17., MUTED), label, hint, with!([app] move || app.archive())))
        }),
    );
    let delete =
        icon_button(icon(Icon::Trash, 17., MUTED), "Supprimer", "Supprimer (Suppr)", with!([app] move || app.delete()));
    let seen = switch(
        with!([app] move || app.current().is_none_or(|mail| mail.seen)),
        with!([app] move |seen, _| {
            let (symbol, label, hint) = match seen {
                true => (Icon::Mail, "Marquer comme non lu", "Marquer comme non lu (U)"),
                false => (Icon::MailOpen, "Marquer comme lu", "Marquer comme lu (U)"),
            };
            icon_button(icon(symbol, 17., MUTED), label, hint, with!([app] move || app.toggle_seen()))
        }),
    );
    let star = switch(
        with!([app] move || app.current().is_some_and(|mail| mail.starred)),
        with!([app] move |starred, _| {
            let (symbol, label, hint) = match starred {
                true => (icon_filled(Icon::Star, 17., TEXT), "Ne plus suivre", "Ne plus suivre (S)"),
                false => (icon(Icon::Star, 17., MUTED), "Suivre", "Suivre (S)"),
            };
            icon_button(symbol, label, hint, with!([app] move || app.toggle_star()))
        }),
    );
    let block = switch_or_none(
        with!([app] move || {
            let received = app.current().is_some_and(|mail| mail.folder == Role::Inbox);
            received.then(|| app.listed() == Place::Blocked)
        }),
        with!([app] move |blocked: Option<bool>, _| {
            let (symbol, label, hint) = match blocked? {
                true => (Icon::Unblock, "Débloquer l'expéditeur", "Débloquer l'expéditeur (B)"),
                false => (Icon::Block, "Bloquer l'expéditeur", "Bloquer l'expéditeur (B)"),
            };
            Some(icon_button(icon(symbol, 17., MUTED), label, hint, with!([app] move || app.block())))
        }),
    );
    row()
        .w_full()
        .h(48.)
        .px(20.)
        .gap(4.)
        .shrink_0()
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(BORDER)
        .when(!is_draft, |view| view.child(archive))
        .child(delete)
        .when(!is_draft, |view| view.child(seen))
        .child(star)
        .when(!is_draft, |view| view.child(block))
        .child(div().flex_grow(1.))
        .when(!is_draft, |view| {
            let reply = with!([app] move || app.reply());
            let forward = with!([app] move || app.forward());
            view.child(icon_button(icon(Icon::Reply, 17., MUTED), "Répondre", "Répondre (R)", reply))
                .child(icon_button(icon(Icon::Forward, 17., MUTED), "Transférer", "Transférer (F)", forward))
        })
}

/// From whom, to whom and when.
fn people(message: &Message) -> View {
    let name = row()
        .w_full()
        .gap(8.)
        .items_center()
        .child(text(message.from.name.clone()).text_size(14.).font_weight(600).shrink_0())
        .child(filling(text(message.from.address.clone()).text_size(12.5).text_color(FAINT).truncate()));
    let to = if message.to.trim().is_empty() { "Sans destinataire".into() } else { format!("À : {}", message.to) };
    row().w_full().py(20.).gap(12.).items_center().child(avatar(&message.from.name)).child(filling(
        column()
            .gap(4.)
            .items_stretch()
            .child(name)
            .child(muted(format!("{to} · {}", clock::long(message.date)), 12.5).truncate()),
    ))
}

/// The first letters of a name, in a circle.
fn avatar(name: &str) -> View {
    let letters: String = name.split_whitespace().take(2).filter_map(|word| word.chars().next()).collect();
    row()
        .size(38., 38.)
        .shrink_0()
        .rounded(19.)
        .items_center()
        .justify_center()
        .border_1()
        .border_color(EDGE)
        .child(text(letters.to_uppercase()).text_size(13.).font_weight(600))
}
