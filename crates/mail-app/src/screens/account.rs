//! The account, and the way to take it off this computer.
use crate::{
    app::{App, Link},
    ui::{self, *},
    with,
};
use zgx::compose::prelude::*;

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let close = with!([app] move || { app.account.set(false); });
        let title = row()
            .w_full()
            .items_center()
            .child(filling(text(app.owner.address.clone()).text_size(15.).font_weight(600).truncate()))
            .child(icon_button(icon(Icon::X, 16., MUTED), "Fermer", "Fermer (Échap)").on_click(close.clone()));
        let about = "Te déconnecter retire de ce PC l'accès, les mails, les brouillons et ce qui attend de partir. \
                     Les mails reçus et envoyés restent dans ta boîte, sur internet.";
        let leave = quiet(None, "Se déconnecter").on_click(with!([app] move || app.leave()));
        // Only when the mailbox refuses: Google takes a password back when the
        // one of the account changes, for one.
        let refused = with!([app] move || matches!(app.link.get(), Link::Failed(_)));
        let again = switch_or_none(
            refused,
            with!([app] move |refused, _| {
                refused.then(|| primary(None, "Se reconnecter").on_click(with!([app] move || app.sign_in())))
            }),
        );
        let content = column()
            .p(20.)
            .gap(16.)
            .items_stretch()
            .child(title)
            .child(muted(about, 13.).line_height(20.).text_wrap(true))
            .child(row().gap(8.).child(again).child(leave));
        ui::dialog("Compte", 420., cx, with!([app] move || app.account.get()), close, content)
    })
}
