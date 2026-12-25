//! What shows before an account is there. Google wants a password made for
//! this program; Microsoft asks the person in their browser.
use super::shell::title_strip;
use crate::{
    menu,
    motion::{QUICK, entering, watch_pointer, while_on},
    session::Session,
    ui::*,
    with,
};
use mail_data::Service;
use std::time::Duration;
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, Key},
    reactive::Signal,
    scene::Insets,
};

const WIDTH: f32 = 420.;

pub const SERVICES: [(&str, Service); 2] = [("Gmail", Service::Google), ("Outlook ou Hotmail", Service::Microsoft)];

pub fn connect(session: &Session) -> View {
    let session = session.clone();
    let shown =
        with!([session] move || (session.busy.get(), session.page.with(Option::is_some), session.service.get()));
    let steps = switch(
        shown,
        with!([session] move |(busy, waiting, service), cx| {
            let step = match (busy, waiting, service) {
            (false, _, Some(Service::Google)) => google(&session, cx),
            (false, _, Some(Service::Microsoft)) => microsoft(&session, cx),
            (false, _, None) => offer(&session),
            (true, false, Some(Service::Google)) => muted("Connexion à Gmail…", 14.),
            (true, false, _) => muted("Un instant…", 14.),
            (true, true, _) => instructions(&session),
            };
            entering(step.w_full(), Duration::from_millis(220), 8.)
        }),
    );
    column().w_full().h_full().items_stretch().child(title_strip()).child(
        column().w_full().flex_grow(1.).items_center().justify_center().pb(60.).child(
            column()
                .w(WIDTH)
                .gap(18.)
                .items_stretch()
                .child(title(&session))
                .child(steps.flex_col().items_stretch().w_full())
                .child(problem(&session.problem)),
        ),
    )
}

/// What is being connected.
fn title(session: &Session) -> View {
    let other = session.has_mails();
    let words = move |service: Option<Service>| match service {
        Some(Service::Google) => "Connecte ton Gmail",
        Some(Service::Microsoft) => "Connecte ton Outlook",
        None if other => "Ajoute une boîte mail",
        None => "Connecte ta boîte mail",
    };
    switch(with!([session] move || session.service.get()), move |service, _| {
        row().gap(13.).items_center().when_some(service, |view, service| view.child(service_mark(service, 26.))).child(
            text(words(service)).heading(1).text_size(26.).font_weight(600).letter_spacing(-0.6).line_height(33.),
        )
    })
}

fn paragraph(words: &str) -> View {
    muted(words, 13.5).line_height(21.).text_wrap(true)
}

fn offer(session: &Session) -> View {
    let lines = SERVICES.map(|(label, service)| {
        choice(label, service).on_click(with!([session] move || session.choose(Some(service))))
    });
    column()
        .gap(26.)
        .items_stretch()
        .child(paragraph("Tes mails vont directement de ta boîte à ce PC, sans passer par un autre serveur."))
        .child(column().items_stretch().children(lines).child(div().h(1.).bg(BORDER)))
        .when(session.has_mails(), |view| {
            view.child(
                row()
                    .ml(-14.)
                    .child(quiet(None, "Retour aux mails").on_click(with!([session] move || session.back_to_mails()))),
            )
        })
}

/// A service, on a line of its own. The arrow moves on under the pointer.
pub fn choice(label: &'static str, service: Service) -> View {
    component(move |cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, &over);
        let arrow = row().shrink_0().child(icon(Icon::Next, 17., TEXT)).reactive_style(move || {
            let part = part.get();
            Styles::new().opacity(0.45 + 0.55 * part).translate(4. * part, 0.)
        });
        plain(label)
            .h(60.)
            .pr(6.)
            .gap(14.)
            .items_center()
            .rounded(0.)
            .border_edges(Insets { top: 1., ..Default::default() })
            .border_color(BORDER)
            .child(service_mark(service, 21.))
            .child(filling(text(label).text_size(15.).font_weight(500)))
            .child(arrow)
            .on_event(watch_pointer(over))
    })
}

/// Where a value is typed, under its name. `caret` is where it starts, for the
/// field the person types in first.
fn boxed(label: &str, hint: &str, value: &Signal<String>, secret: bool, first: Option<&mut Context>) -> View {
    let start = value.with_untracked(String::len);
    let field = text_input(label, value.clone())
        .placeholder(hint)
        .placeholder_color(FAINT)
        .apply(bare_field)
        .text_size(14.)
        .flex_grow(1.)
        .flex_basis(0.)
        .min_w(0.)
        .secure(secret);
    let field = match first {
        Some(cx) => focused(field, start, cx),
        None => field,
    };
    let field = filling(menu::editing(field));
    let line = row()
        .h(34.)
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(EDGE)
        .child(field);
    column().items_stretch().child(paragraph(label)).child(line)
}

/// The end of a form: what sends it, Enter too, and the way back.
fn form(session: &Session, service: Service, label: &str, content: View) -> View {
    let enter = with!([session] move |event: &mut EventContext| {
        if let InputEvent::KeyDown { key: Key::Enter, repeat: false, .. } = &event.event {
            event.prevent_default();
            event.stop_propagation();
            session.connect(service);
        }
    });
    let buttons = row()
        .gap(8.)
        .child(primary(None, label).on_click(with!([session] move || session.connect(service))))
        .child(quiet(None, "Retour").on_click(with!([session] move || session.choose(None))));
    column().gap(18.).items_stretch().child(content.on_event(enter)).child(buttons)
}

fn step(number: &str, words: &str) -> View {
    row()
        .gap(12.)
        .items_start()
        .child(text(number).w(9.).shrink_0().text_size(13.5).line_height(21.).font_weight(600))
        .child(filling(text(words).text_size(13.5).line_height(21.).text_wrap(true)))
}

/// Google takes no other program than those it verified, but for a password
/// that the person makes for it.
fn google(session: &Session, cx: &mut Context) -> View {
    let page = |number: &str, words: &str, url: &'static str| {
        let open = quiet(None, "Ouvrir").on_click(with!([session] move || session.visit(url)));
        row().gap(12.).items_center().child(filling(step(number, words))).child(open)
    };
    let steps = column()
        .gap(12.)
        .items_stretch()
        .child(page(
            "1",
            "Active la validation en deux étapes. Si c'est déjà fait, passe à la suite.",
            "https://myaccount.google.com/signinoptions/twosv",
        ))
        .child(page(
            "2",
            "Crée un mot de passe d'application. Comme nom, écris Mail.",
            "https://myaccount.google.com/apppasswords",
        ))
        .child(step("3", "Google affiche 16 lettres : copie-les et colle-les ici."));
    // Back here after a refusal, the letters are what to type again.
    let (first, second) = match session.address.with_untracked(String::is_empty) {
        true => (Some(cx), None),
        false => (None, Some(cx)),
    };
    let fields = column()
        .gap(14.)
        .items_stretch()
        .child(boxed("Ton adresse Gmail", "prenom.nom@gmail.com", &session.address, false, first))
        .child(boxed("Les 16 lettres", "", &session.password, true, second));
    let content = column()
        .gap(18.)
        .items_stretch()
        .child(paragraph("Google demande un mot de passe réservé à cette appli. C'est à faire une seule fois."))
        .child(steps)
        .child(fields);
    let kept = "Il est rangé dans le coffre de Windows. Tu peux le supprimer quand tu veux, sur la page de l'étape 2.";
    form(session, Service::Google, "Se connecter", content)
        .child(muted(kept, 12.5).text_color(FAINT).line_height(19.).text_wrap(true))
}

/// Microsoft does not tell whose mailbox it opens: the person does. What the
/// access is for has to be read before it is asked.
fn microsoft(session: &Session, cx: &mut Context) -> View {
    let what = "Microsoft te demandera d'autoriser Pimalaya, le logiciel libre qui transporte tes mails. Il pourra \
                lire, envoyer et ranger tes mails, seulement quand tu le demandes ici.";
    let privacy = plain("Règles de confidentialité de Pimalaya")
        .justify_start()
        .child(text("Règles de confidentialité").text_size(12.5).text_color(FAINT))
        .on_click(with!([session] move || session.visit("https://pimalaya.org/privacy/")));
    let field = boxed("Ton adresse Outlook ou Hotmail", "prenom.nom@outlook.com", &session.address, false, Some(cx));
    let content = column().gap(18.).items_stretch().child(paragraph(what)).child(field);
    form(session, Service::Microsoft, "Continuer", content).child(privacy)
}

fn instructions(session: &Session) -> View {
    column()
        .gap(18.)
        .items_stretch()
        .child(paragraph("La suite se passe dans ton navigateur, sur la page de Microsoft."))
        .child(
            column()
                .gap(10.)
                .items_stretch()
                .child(step("1", "Connecte-toi au compte de cette adresse."))
                .child(step("2", "Accepte l'accès demandé par Pimalaya, puis reviens ici.")),
        )
        .child(
            row()
                .gap(8.)
                .child(quiet(None, "Rouvrir la page").on_click(with!([session] move || session.open_page())))
                .child(quiet(None, "Annuler").on_click(with!([session] move || session.give_up()))),
        )
}
