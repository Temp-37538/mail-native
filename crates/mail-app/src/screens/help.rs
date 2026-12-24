//! The keys of the app.
use crate::{
    app::App,
    ui::{self, *},
    with,
};
use zgx::compose::prelude::*;

const SHORTCUTS: [(&str, &[&str]); 16] = [
    ("Mail suivant, précédent", &["↓", "↑", "J", "K"]),
    ("Sauter une page", &["Page ↓", "Page ↑"]),
    ("Archiver, ou remettre en réception", &["E"]),
    ("Supprimer", &["Suppr"]),
    ("Marquer comme lu ou non lu", &["U"]),
    ("Suivre", &["S"]),
    ("Bloquer ou débloquer l'expéditeur", &["B"]),
    ("Annuler la dernière action", &["Z", "Ctrl Z"]),
    ("Nouveau mail", &["C", "Ctrl N"]),
    ("Répondre", &["R"]),
    ("Transférer", &["F"]),
    ("Modifier un brouillon", &["M"]),
    ("Rechercher", &["/", "Ctrl K"]),
    ("Recevoir les nouveaux mails", &["F5"]),
    ("Fermer, ou vider la recherche", &["Échap"]),
    ("Envoyer", &["Ctrl Entrée"]),
];

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let line = |(label, all): (&str, &[&str])| {
            row()
                .w_full()
                .h(30.)
                .gap(6.)
                .items_center()
                .child(filling(muted(label, 13.)))
                .children(all.iter().map(|label| keys(label)).collect::<Vec<_>>())
        };
        let close = with!([app] move || { app.help.set(false); });
        let title = row()
            .w_full()
            .mb(8.)
            .items_center()
            .child(filling(text("Raccourcis clavier").text_size(15.).font_weight(600)))
            .child(icon_button(icon(Icon::X, 16., MUTED), "Fermer", "Fermer (Échap)", close.clone()));
        let content = column().p(20.).items_stretch().child(title).children(SHORTCUTS.map(line));
        ui::dialog("Raccourcis clavier", 460., cx, with!([app] move || app.help.get()), close, content)
    })
}
