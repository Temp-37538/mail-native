//! What shows before an account is there: Google, asked in the browser.
use super::shell::title_bar;
use crate::{session::Session, ui::*, with};
use zgx::compose::prelude::*;

const WIDTH: f32 = 400.;

pub fn connect(session: &Session) -> View {
    let session = session.clone();
    let shown = with!([session] move || (session.busy.get(), session.page.with(Option::is_some)));
    let steps = switch(
        shown,
        with!([session] move |(busy, waiting), _| match (busy, waiting) {
            (false, _) => offer(&session),
            (true, false) => muted("Un instant…", 14.),
            (true, true) => instructions(&session),
        }),
    );
    column().w_full().h_full().items_stretch().child(title_bar()).child(
        column().w_full().flex_grow(1.).items_center().justify_center().pb(60.).child(
            column()
                .w(WIDTH)
                .gap(18.)
                .items_stretch()
                .child(text("Connecte ton Gmail").heading(1).text_size(22.).font_weight(600).line_height(30.))
                .child(steps.flex_col().items_stretch().w_full())
                .child(problem(&session.problem)),
        ),
    )
}

fn paragraph(words: &str) -> View {
    muted(words, 13.5).line_height(21.).text_wrap(true)
}

/// What the access is for has to be read before it is asked of Google.
fn offer(session: &Session) -> View {
    let what = "Google te demandera d'autoriser Pimalaya, le logiciel libre qui transporte tes mails. Il pourra lire, \
                envoyer et ranger les mails de ton Gmail, seulement quand tu le demandes ici. Tout va directement \
                de Google à ce PC, sans passer par un autre serveur.";
    let privacy = plain("Règles de confidentialité de Pimalaya")
        .justify_start()
        .child(text("Règles de confidentialité").text_size(12.5).text_color(FAINT))
        .on_click(with!([session] move || {
            session.tasks.spawn(async {
                let _ = zgx_desktop::open_url("https://pimalaya.org/privacy/").await;
            });
        }));
    column()
        .gap(18.)
        .items_stretch()
        .child(paragraph(what))
        .child(primary(None, "Continuer avec Google").on_click(with!([session] move || session.connect())))
        .child(privacy)
}

fn instructions(session: &Session) -> View {
    let step = |number: &str, words: &str| {
        row()
            .gap(12.)
            .items_start()
            .child(text(number).text_size(13.5).line_height(21.).font_weight(600))
            .child(filling(text(words).text_size(13.5).line_height(21.).text_wrap(true)))
    };
    column()
        .gap(18.)
        .items_stretch()
        .child(paragraph("La suite se passe dans ton navigateur, sur la page de Google."))
        .child(
            column()
                .gap(10.)
                .items_stretch()
                .child(step("1", "Choisis ton compte Gmail."))
                .child(step(
                    "2",
                    "Si Google dit qu'il n'a pas validé l'application, clique sur «\u{a0}Paramètres avancés\u{a0}», \
                     puis sur «\u{a0}Accéder à…\u{a0}» en bas.",
                ))
                .child(step("3", "Accepte l'accès à Gmail, puis reviens ici.")),
        )
        .child(
            row()
                .gap(8.)
                .child(quiet(None, "Rouvrir la page").on_click(with!([session] move || session.open_page())))
                .child(quiet(None, "Annuler").on_click(with!([session] move || session.give_up()))),
        )
}
