//! The accounts, the way to add one or to take it off this computer, and the
//! list of the keys.
use super::sidebar::state_name;
use crate::{
    app::{App, Line, Link},
    ui::{self, *},
    with,
};
use std::rc::Rc;
use zgx::{compose::prelude::*, reactive::Signal, scene::Insets};

const ABOUT_LEAVING: &str = "Te déconnecter retire de ce PC l'accès, les mails, les brouillons et ce qui attend de \
                             partir de cette adresse. Les mails reçus et envoyés restent dans ta boîte, sur internet.";

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // The account about to be left, once asked.
        let leaving: Signal<Option<u32>> = cx.state(None);
        let close = with!([app, leaving] move || {
            app.settings.set(false);
            leaving.set(None);
        });
        let title = row()
            .w_full()
            .items_center()
            .child(filling(text("Réglages").text_size(15.).font_weight(600)))
            .child(icon_button(icon(Icon::X, 16., MUTED), "Fermer", "Fermer (Échap)", close.clone()));
        let content = switch(
            with!([leaving] move || leaving.get()),
            with!([app, leaving] move |number, _| {
                match app.lines.iter().find(|line| Some(line.number) == number) {
                    Some(line) => confirm(&app, line, &leaving),
                    None => overview(&app, &leaving),
                }
            }),
        );
        let content =
            column().p(20.).gap(12.).items_stretch().child(title).child(content.flex_col().items_stretch().w_full());
        ui::dialog("Réglages", 480., cx, with!([app] move || app.settings.get()), close, content)
    })
}

fn overview(app: &App, leaving: &Signal<Option<u32>>) -> View {
    let help = with!([app] move || {
        app.settings.set(false);
        app.help.set(true);
    });
    column()
        .items_stretch()
        .children(app.lines.iter().map(|line| account(app, line, leaving)).collect::<Vec<_>>())
        .child(
            row()
                .mt(16.)
                .gap(8.)
                .child(primary(Some(Icon::Plus), "Ajouter un compte").on_click(with!([app] move || app.add_account())))
                .child(quiet(Some(Icon::Keyboard), "Raccourcis clavier").on_click(help)),
        )
}

fn account(app: &App, line: &Rc<Line>, leaving: &Signal<Option<u32>>) -> View {
    let number = line.number;
    let state = with!([line] move || state_name(&line.link.get(), line.waiting.get()));
    // Only when the mailbox refuses: Google takes a password back when the
    // one of the account changes, for one.
    let again = switch_or_none(
        with!([line] move || matches!(line.link.get(), Link::Failed(_))),
        with!([app] move |refused, _| {
            refused.then(|| primary(None, "Se reconnecter").on_click(with!([app] move || app.sign_in(number))))
        }),
    );
    let leave = quiet(None, "Se déconnecter").on_click(with!([leaving] move || {
        leaving.set(Some(number));
    }));
    let symbol = line.service.map_or_else(|| mark(&line.mark, 24.), |service| service_mark(service, 20.));
    let words = column()
        .gap(2.)
        .items_stretch()
        .child(text(line.owner.address.clone()).text_size(13.5).font_weight(500).truncate())
        .child(text_signal(state).text_size(12.).text_color(FAINT));
    row()
        .w_full()
        .py(12.)
        .gap(10.)
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(LINE)
        .child(row().w(26.).shrink_0().justify_center().child(symbol))
        .child(filling(words))
        .child(again.shrink_0())
        .child(leave)
}

fn confirm(app: &App, line: &Line, leaving: &Signal<Option<u32>>) -> View {
    let number = line.number;
    let leave = with!([app, leaving] move || {
        leaving.set(None);
        app.leave(number);
    });
    let stay = with!([leaving] move || {
        leaving.set(None);
    });
    column()
        .gap(16.)
        .items_stretch()
        .child(text(format!("Déconnecter {} ?", line.owner.address)).font_weight(500).text_wrap(true))
        .child(muted(ABOUT_LEAVING, 13.).line_height(20.).text_wrap(true))
        .child(
            row()
                .gap(8.)
                .child(primary(None, "Se déconnecter").on_click(leave))
                .child(quiet(None, "Annuler").on_click(stay)),
        )
}
