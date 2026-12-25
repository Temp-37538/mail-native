//! The end of the app on this computer: what shows once everything is erased.
use super::shell::title_strip;
use crate::{session::Session, ui::*, with};
use std::env;
use zgx::compose::prelude::*;

pub fn erasing() -> View {
    page(vec![muted("Mail efface tout ce qu'il a gardé sur ce PC…", 14.)])
}

pub fn erased(session: &Session, left: Option<&str>) -> View {
    let program = env::current_exe().ok().and_then(|file| Some(file.file_name()?.to_str()?.to_owned()));
    let program = program.unwrap_or_else(|| "Mail.exe".into());
    let (title, words) = match left {
        None => (
            "Tout est effacé",
            format!(
                "Il ne reste que le fichier {program}, que Mail ne peut pas supprimer lui-même. Ferme Mail, puis mets-le à la corbeille."
            ),
        ),
        Some(why) => ("Tout n'a pas pu être effacé", why.to_owned()),
    };
    let again = quiet(None, "Réessayer").on_click(with!([session] move || session.erase()));
    page(vec![
        text(title).heading(1).text_size(26.).font_weight(600).letter_spacing(-0.6).line_height(33.),
        muted(words, 14.).line_height(22.).text_wrap(true),
        row()
            .mt(8.)
            .gap(8.)
            .child(primary(None, "Fermer Mail").on_click(with!([session] move || session.quit())))
            .when(left.is_some(), |view| view.child(again)),
    ])
}

fn page(content: Vec<View>) -> View {
    column().w_full().h_full().items_stretch().child(title_strip()).child(
        column()
            .w_full()
            .flex_grow(1.)
            .items_center()
            .justify_center()
            .pb(60.)
            .child(column().w(420.).gap(14.).items_stretch().children(content)),
    )
}
