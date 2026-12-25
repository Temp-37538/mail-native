//! The keys of the app.
use crate::ui::*;
use zgx::{compose::prelude::*, scene::Insets};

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
    ("Fermer le mail, ou vider la recherche", &["Échap"]),
    ("Envoyer", &["Ctrl Entrée"]),
];

pub fn shortcuts() -> View {
    let line = |(label, all): (&str, &[&str])| {
        row()
            .w_full()
            .h(38.)
            .gap(6.)
            .items_center()
            .border_edges(Insets { bottom: 1., ..Default::default() })
            .border_color(LINE)
            .child(filling(text(label.to_owned()).text_size(13.5)))
            .children(all.iter().map(|label| keys(label)).collect::<Vec<_>>())
    };
    column().items_stretch().children(SHORTCUTS.map(line))
}
