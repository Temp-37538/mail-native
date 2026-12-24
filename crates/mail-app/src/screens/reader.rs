//! The mail open, and what can be done with it.
use super::{list::subject, sidebar::place_icon};
use crate::{app::App, clock, ui::*, with};
use mail_data::{Attachment, Message, Role};
use std::rc::Rc;
use zgx::{
    compose::prelude::*,
    scene::{Color, Insets},
};

/// The widest a line of text is comfortable to read.
const COLUMN: f32 = 720.;

pub fn reader(app: &App) -> View {
    filling(
        switch(
            with!([app] move || app.message.get()),
            with!([app] move |message, cx| match message {
                Some(message) => open(&app, &message, cx),
                None => {
                    let place = app.runtime.untracked(|| app.place.get());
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
    let content = column()
        .w_full()
        .max_w(COLUMN)
        .px(32.)
        .pt(28.)
        .pb(48.)
        .items_stretch()
        .child(
            text(subject(&message.subject))
                .heading(1)
                .text_size(22.)
                .font_weight(600)
                .line_height(30.)
                .text_wrap(true)
                .selectable(true),
        )
        .child(people(message))
        .child(text(message.body.clone()).text_size(14.5).line_height(24.).text_wrap(true).selectable(true))
        .when(!message.attachments.is_empty(), |view| view.child(attachments(&message.attachments)))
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
        app.current().is_some_and(|mail| matches!(mail.folder, Role::Archive | Role::Trash))
    });
    let archive = switch(
        put_away,
        with!([app] move |away, _| {
            let (symbol, label, hint) = match away {
                true => (Icon::Back, "Remettre en réception", "Remettre en réception (E)"),
                false => (Icon::Archive, "Archiver", "Archiver (E)"),
            };
            icon_button(icon(symbol, 17., MUTED), label, hint).on_click(with!([app] move || app.archive()))
        }),
    );
    let delete = icon_button(icon(Icon::Trash, 17., MUTED), "Supprimer", "Supprimer (Suppr)")
        .on_click(with!([app] move || app.delete()));
    let seen = switch(
        with!([app] move || app.current().is_none_or(|mail| mail.seen)),
        with!([app] move |seen, _| {
            let (symbol, label, hint) = match seen {
                true => (Icon::Mail, "Marquer comme non lu", "Marquer comme non lu (U)"),
                false => (Icon::MailOpen, "Marquer comme lu", "Marquer comme lu (U)"),
            };
            icon_button(icon(symbol, 17., MUTED), label, hint).on_click(with!([app] move || app.toggle_seen()))
        }),
    );
    let star = switch(
        with!([app] move || app.current().is_some_and(|mail| mail.starred)),
        with!([app] move |starred, _| {
            let (symbol, label, hint) = match starred {
                true => (icon_filled(Icon::Star, 17., STAR), "Ne plus suivre", "Ne plus suivre (S)"),
                false => (icon(Icon::Star, 17., MUTED), "Suivre", "Suivre (S)"),
            };
            icon_button(symbol, label, hint).on_click(with!([app] move || app.toggle_star()))
        }),
    );
    let answer = |symbol, label, hint| icon_button(icon(symbol, 17., MUTED), label, hint);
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
        .child(div().flex_grow(1.))
        .when(!is_draft, |view| {
            view.child(answer(Icon::Reply, "Répondre", "Répondre (R)").on_click(with!([app] move || app.reply())))
                .child(
                    answer(Icon::Forward, "Transférer", "Transférer (F)").on_click(with!([app] move || app.forward())),
                )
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

/// The first letters of a name, in a colour of its own.
fn avatar(name: &str) -> View {
    let letters: String = name.split_whitespace().take(2).filter_map(|word| word.chars().next()).collect();
    let color = COLORS[name.bytes().map(usize::from).sum::<usize>() % COLORS.len()];
    row()
        .size(38., 38.)
        .shrink_0()
        .rounded(19.)
        .items_center()
        .justify_center()
        .bg(fade(color, 0.18))
        .child(text(letters.to_uppercase()).text_size(13.).font_weight(600).text_color(color))
}

const COLORS: [Color; 6] = [
    Color(171, 161, 249, 255),
    Color(125, 196, 228, 255),
    Color(120, 210, 170, 255),
    Color(237, 177, 133, 255),
    Color(240, 150, 175, 255),
    Color(214, 200, 130, 255),
];

fn attachments(files: &[Attachment]) -> View {
    let card = |file: &Attachment| {
        row()
            .h(44.)
            .px(12.)
            .gap(10.)
            .items_center()
            .rounded(8.)
            .bg(CARD)
            .border_1()
            .border_color(BORDER)
            .child(icon(Icon::File, 17., MUTED))
            .child(text(file.name.clone()).text_size(13.))
            .child(text(weight(file.bytes)).text_size(12.).text_color(FAINT))
    };
    row().w_full().mt(28.).gap(8.).flex_wrap().children(files.iter().map(card).collect::<Vec<_>>())
}
