//! The keys of the app.
use super::settings::heading;
use crate::ui::*;
use zgx::{compose::prelude::*, scene::Insets};

const SHORTCUTS: [(&str, &[&str]); 22] = [
    ("Mail suivant, précédent", &["↓", "↑", "J", "K"]),
    ("Sauter une page", &["Page ↓", "Page ↑"]),
    ("Choisir plusieurs mails, un par un", &["Ctrl clic"]),
    ("Choisir tous les mails jusqu'à celui-ci", &["Maj clic"]),
    ("Choisir tous les mails affichés", &["Ctrl A"]),
    ("Archiver, ou remettre en réception", &["E"]),
    ("Supprimer", &["Suppr"]),
    ("Marquer comme lu ou non lu", &["U"]),
    ("Suivre", &["S"]),
    ("Bloquer ou débloquer l'expéditeur", &["B"]),
    ("Annuler la dernière action", &["Z", "Ctrl Z"]),
    ("Nouveau mail", &["C", "Ctrl N"]),
    ("Répondre", &["R"]),
    ("Répondre à tous", &["A"]),
    ("Transférer", &["F"]),
    ("Modifier un brouillon", &["M"]),
    ("Rechercher", &["/", "Ctrl K"]),
    ("Recevoir les nouveaux mails", &["F5"]),
    ("Désélectionner, fermer le mail, vider la recherche", &["Échap"]),
    ("Envoyer", &["Ctrl Entrée"]),
    ("Mettre en gras", &["Ctrl B"]),
    ("Commencer une liste", &["- Espace", "1. Espace"]),
];

/// What can be typed in the search field, beside words.
const SEARCHES: [(&str, &[&str]); 5] = [
    ("Envoyé par quelqu'un", &["de:léa"]),
    ("Envoyé à quelqu'un, en copie aussi", &["à:léa"]),
    ("Dans l'objet seulement", &["objet:devis"]),
    ("Avec une pièce jointe, ou celle de ce nom", &["pj:", "pj:facture"]),
    ("Des mots qui se suivent", &["\"devis cuisine\""]),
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
    column()
        .items_stretch()
        .children(SHORTCUTS.map(line))
        .child(heading("Préciser une recherche").mt(28.))
        .children(SEARCHES.map(line))
}
