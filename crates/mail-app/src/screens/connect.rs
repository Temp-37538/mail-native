//! What shows before an account is there: its address and its key.
use super::shell::title_bar;
use crate::{session::Session, ui::*, with};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, Key},
    reactive::Signal,
};

const WIDTH: f32 = 360.;

pub fn connect(session: &Session) -> View {
    let session = session.clone();
    component(move |cx| {
        let boxed = |label: &str, field: View| {
            column().gap(6.).items_stretch().child(muted(label, 13.)).child(
                row()
                    .w_full()
                    .h(38.)
                    .px(12.)
                    .items_center()
                    .rounded(8.)
                    .bg(CARD)
                    .border_1()
                    .border_color(EDGE)
                    .child(filling(field)),
            )
        };
        let field = |label: &str, hint: &str, value: &Signal<String>| {
            text_input(label, value.clone()).placeholder(hint).placeholder_color(FAINT).apply(bare_field).text_size(14.)
        };
        let address = focused(field("Adresse mail", "nom@agentmail.to", &session.address), 0, cx);
        let key = field("Clé", "", &session.key).secure(true);
        let button = switch(
            with!([session] move || session.busy.get()),
            with!([session] move |busy, _| match busy {
                true => row().h(34.).items_center().justify_center().child(muted("Connexion…", 13.)),
                false => primary(None, "Se connecter").w_full().on_click(with!([session] move || session.connect())),
            }),
        );
        let promise = "La clé se crée sur console.agentmail.to, rubrique « API Keys ». \
                       Elle est rangée dans le coffre de Windows et ne sert qu'à ouvrir ta boîte mail.";
        let form = column()
            .w(WIDTH)
            .gap(16.)
            .items_stretch()
            .child(text("Connecte ta boîte mail").heading(1).text_size(22.).font_weight(600).line_height(30.))
            .child(boxed("Adresse mail", address))
            .child(boxed("Clé AgentMail", key))
            .child(button.flex_col().items_stretch().w_full())
            .child(problem(&session.problem))
            .child(muted(promise, 12.5).text_color(FAINT).line_height(19.).text_wrap(true));
        let keys = with!([session] move |event: &mut EventContext| {
            if let InputEvent::KeyDown { key: Key::Enter, repeat: false, .. } = &event.event {
                event.prevent_default();
                event.stop_propagation();
                session.connect();
            }
        });
        column()
            .w_full()
            .h_full()
            .items_stretch()
            .on_event(keys)
            .child(title_bar())
            .child(column().w_full().flex_grow(1.).items_center().justify_center().pb(60.).child(form))
    })
}
