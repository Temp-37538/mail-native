//! Over all the rest, while the app that was asked to close sends its mails.
use crate::{
    app::{App, Closing},
    ui::{self, *},
    with,
};
use zgx::compose::prelude::*;

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let shown = with!([app] move || app.closing.with(Option::is_some));
        let stay = with!([app] move || app.stay());
        // What it says stays as it fades.
        let stuck = cx.state(false);
        cx.retain(app.runtime.effect(with!([app, stuck] move || {
            if let Some(closing) = app.closing.get() {
                stuck.set(closing == Closing::Stuck);
            }
        })));
        let title = with!([stuck] move || match stuck.get() {
            true => "Un mail n'est pas encore parti".to_owned(),
            false => "Envoi en cours…".to_owned(),
        });
        let about = with!([stuck] move || match stuck.get() {
            true => "Le serveur ne l'a pas pris. Vérifie ta connexion internet. Si tu fermes, il partira quand tu \
                     rouvriras l'appli."
                .to_owned(),
            false => "L'appli se ferme toute seule dès que c'est parti.".to_owned(),
        });
        let content = column()
            .p(20.)
            .gap(10.)
            .items_stretch()
            .child(text_signal(title).text_size(15.).font_weight(600))
            .child(text_signal(about).text_size(13.).text_color(MUTED).line_height(20.).text_wrap(true))
            .child(
                row()
                    .mt(8.)
                    .gap(8.)
                    .justify_end()
                    .child(quiet(None, "Fermer quand même").on_click(with!([app] move || app.close_now())))
                    .child(primary(None, "Garder ouvert").on_click(stay.clone())),
            );
        ui::dialog("Fermeture", 420., cx, shown, stay, content)
    })
}
