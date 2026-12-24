//! What shows before an account is there: Google or Microsoft, asked in the
//! browser.
use super::shell::title_bar;
use crate::{
    session::{Service, Session},
    ui::*,
    with,
};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, Key},
};

const WIDTH: f32 = 400.;

pub fn connect(session: &Session) -> View {
    let session = session.clone();
    let shown =
        with!([session] move || (session.busy.get(), session.page.with(Option::is_some), session.service.get()));
    let steps = switch(
        shown,
        with!([session] move |(busy, waiting, service), cx| match (busy, waiting, service) {
            (false, _, Some(Service::Microsoft)) => address(&session, cx),
            (false, ..) => offer(&session),
            (true, false, _) => muted("Un instant…", 14.),
            (true, true, service) => instructions(&session, service.unwrap_or(Service::Google)),
        }),
    );
    column().w_full().h_full().items_stretch().child(title_bar()).child(
        column().w_full().flex_grow(1.).items_center().justify_center().pb(60.).child(
            column()
                .w(WIDTH)
                .gap(18.)
                .items_stretch()
                .child(text("Connecte ta boîte mail").heading(1).text_size(22.).font_weight(600).line_height(30.))
                .child(steps.flex_col().items_stretch().w_full())
                .child(problem(&session.problem)),
        ),
    )
}

fn paragraph(words: &str) -> View {
    muted(words, 13.5).line_height(21.).text_wrap(true)
}

/// What the access is for has to be read before it is asked of a service.
fn offer(session: &Session) -> View {
    let what = "Google ou Microsoft te demandera d'autoriser Pimalaya, le logiciel libre qui transporte tes mails. Il \
                pourra lire, envoyer et ranger tes mails, seulement quand tu le demandes ici. Tout va directement de \
                ta boîte à ce PC, sans passer par un autre serveur.";
    let privacy = plain("Règles de confidentialité de Pimalaya")
        .justify_start()
        .child(text("Règles de confidentialité").text_size(12.5).text_color(FAINT))
        .on_click(with!([session] move || {
            session.tasks.spawn(async {
                let _ = zgx_desktop::open_url("https://pimalaya.org/privacy/").await;
            });
        }));
    let google =
        primary(None, "Continuer avec Google").on_click(with!([session] move || session.connect(Service::Google)));
    let outlook = quiet(None, "Continuer avec Outlook")
        .on_click(with!([session] move || session.choose(Some(Service::Microsoft))));
    column()
        .gap(18.)
        .items_stretch()
        .child(paragraph(what))
        .child(column().gap(10.).items_stretch().child(google).child(outlook))
        .child(privacy)
}

/// Microsoft does not tell whose mailbox it opens: the person does.
fn address(session: &Session, cx: &mut Context) -> View {
    const LABEL: &str = "Ton adresse Outlook ou Hotmail";
    let start = session.address.with_untracked(String::len);
    let field = text_input(LABEL, session.address.clone())
        .placeholder("prenom.nom@outlook.com")
        .placeholder_color(FAINT)
        .apply(bare_field)
        .text_size(14.)
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.);
    let enter = with!([session] move |event: &mut EventContext| {
        if let InputEvent::KeyDown { key: Key::Enter, repeat: false, .. } = &event.event {
            event.prevent_default();
            event.stop_propagation();
            session.connect(Service::Microsoft);
        }
    });
    let line = row()
        .h(40.)
        .px(12.)
        .items_center()
        .rounded(8.)
        .border_1()
        .border_color(EDGE)
        .on_event(enter)
        .child(focused(field, start, cx));
    column().gap(18.).items_stretch().child(column().gap(8.).items_stretch().child(paragraph(LABEL)).child(line)).child(
        row()
            .gap(8.)
            .child(primary(None, "Continuer").on_click(with!([session] move || session.connect(Service::Microsoft))))
            .child(quiet(None, "Retour").on_click(with!([session] move || session.choose(None)))),
    )
}

fn instructions(session: &Session, service: Service) -> View {
    let step = |number: &str, words: &str| {
        row()
            .gap(12.)
            .items_start()
            .child(text(number).text_size(13.5).line_height(21.).font_weight(600))
            .child(filling(text(words).text_size(13.5).line_height(21.).text_wrap(true)))
    };
    let (name, steps): (_, &[&str]) = match service {
        Service::Google => (
            "Google",
            &[
                "Choisis ton compte Gmail.",
                "Si Google dit qu'il n'a pas validé l'application, clique sur «\u{a0}Paramètres avancés\u{a0}», \
                 puis sur «\u{a0}Accéder à…\u{a0}» en bas.",
                "Accepte l'accès à Gmail, puis reviens ici.",
            ],
        ),
        Service::Microsoft => (
            "Microsoft",
            &["Connecte-toi au compte de cette adresse.", "Accepte l'accès demandé par Pimalaya, puis reviens ici."],
        ),
    };
    let mut list = column().gap(10.).items_stretch();
    for (number, words) in (1..).zip(steps) {
        list = list.child(step(&number.to_string(), words));
    }
    column()
        .gap(18.)
        .items_stretch()
        .child(paragraph(&format!("La suite se passe dans ton navigateur, sur la page de {name}.")))
        .child(list)
        .child(
            row()
                .gap(8.)
                .child(quiet(None, "Rouvrir la page").on_click(with!([session] move || session.open_page())))
                .child(quiet(None, "Annuler").on_click(with!([session] move || session.give_up()))),
        )
}
