//! What a mail holds: its page or its text, and its files.
use crate::{
    app::{App, Peek},
    files,
    ui::{self, *},
    with,
};
use mail_data::{Message, Page};
use std::{rc::Rc, sync::Arc};
use zgx::{
    compose::prelude::*,
    platform::{FilePicker, PlatformService},
    style::ObjectFit,
};

/// A mail that is only text.
pub fn plain(body: &str) -> View {
    text(body.to_owned()).text_size(14.5).line_height(24.).text_wrap(true).selectable(true)
}

/// A mail as its sender laid it out, with what to do about its images.
pub fn page(app: &App, page: &Arc<Page>) -> View {
    let hidden = with!([app, page] move || page.remote && !app.sheet.remote.get());
    let banner = switch_or_none(hidden, with!([app, page] move |hidden, _| hidden.then(|| banner(&app, &page))));
    let pointed = with!([app] move || app.sheet.pointed());
    let pointed = switch_or_none(pointed, |address, _| address.map(|address| destination(&address)));
    let sheet = app.sheet.view().w_full().h_full().rounded(8.).overflow_hidden();
    column().w_full().flex_grow(1.).flex_basis(0.).min_h(0.).px(16.).pb(16.).items_stretch().child(banner).child(
        overlay()
            .w_full()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_h(0.)
            .child(sheet)
            .child(div().absolute().left(8.).bottom(8.).max_w(560.).child(pointed)),
    )
}

/// The images would tell the sender that the mail is read: only when asked.
fn banner(app: &App, page: &Arc<Page>) -> View {
    let show = with!([app, page] move || app.sheet.show(&page, true));
    row()
        .w_full()
        .h(44.)
        .pl(14.)
        .pr(5.)
        .mb(12.)
        .gap(12.)
        .shrink_0()
        .items_center()
        .rounded(8.)
        .bg(CARD)
        .child(filling(muted("Les images de ce mail viennent d'internet.", 13.).truncate()))
        .child(quiet(None, "Afficher les images ?").on_click(show))
}

/// Where the link under the pointer leads.
fn destination(address: &str) -> View {
    row()
        .px(10.)
        .h(26.)
        .items_center()
        .rounded(6.)
        .bg(CARD)
        .border_1()
        .border_color(EDGE)
        .child(text(address.to_owned()).text_size(12.).text_color(MUTED).truncate())
}

/// The files of a mail: a click opens one, the arrow saves it.
pub fn files(app: &App, message: &Rc<Message>) -> View {
    let (app, message) = (app.clone(), message.clone());
    component(move |cx| {
        let platform = cx.try_service::<PlatformService>();
        let tasks = cx.tasks();
        let card = |(at, file): (usize, &mail_data::Attachment)| {
            let (id, name) = (message.id.clone(), files::safe_name(&file.name));
            let symbol = if files::kind(&name) == files::Kind::Picture { Icon::Image } else { Icon::File };
            let open = plain_button(&format!("Ouvrir {name}"))
                .h_full()
                .pl(12.)
                .gap(10.)
                .items_center()
                .child(icon(symbol, 17., MUTED))
                .child(text(name.clone()).text_size(13.).truncate().max_w(260.))
                .child(text(weight(file.bytes)).text_size(12.).text_color(FAINT).shrink_0())
                .on_click(with!([app, id, name] move || app.open_file(&id, at, name.clone())));
            let save = with!([app, platform, tasks] move || {
                let Some(platform) = platform.clone() else { return };
                let picker = FilePicker {
                    title: "Enregistrer la pièce jointe".into(),
                    directory: files::downloads(),
                    file_name: Some(name.clone()),
                    ..Default::default()
                };
                let (app, id) = (app.clone(), id.clone());
                tasks.spawn(async move {
                    if let Ok(Some(path)) = platform.0.save_file(picker).await {
                        app.save_file(&id, at, path);
                    }
                });
            });
            let view = row()
                .h(44.)
                .pr(5.)
                .gap(4.)
                .items_center()
                .rounded(8.)
                .border_1()
                .border_color(EDGE)
                .child(open)
                .child(icon_button(icon(Icon::Download, 16., MUTED), "Enregistrer", "Enregistrer", save));
            tinted(view, CARD, RAISED)
        };
        row()
            .w_full()
            .mb(16.)
            .gap(8.)
            .flex_wrap()
            .children(message.attachments.iter().enumerate().map(card).collect::<Vec<_>>())
    })
}

fn plain_button(label: &str) -> View {
    ui::plain(label)
}

/// Before a link that leads elsewhere than it says.
pub fn doubt(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let shown = with!([app] move || app.doubt.get().is_some());
        let close = with!([app] move || { app.doubt.set(None); });
        let address = with!([app] move || app.doubt.get().unwrap_or_default());
        let go = with!([app] move || {
            if let Some(address) = app.doubt.get_untracked() {
                app.doubt.set(None);
                app.browse(address);
            }
        });
        let content = column()
            .p(20.)
            .gap(14.)
            .items_stretch()
            .child(text("Ce lien ne mène pas où il le dit").text_size(15.).font_weight(600))
            .child(
                muted("Son texte annonce un autre site. Il mène en fait ici :", 13.).line_height(20.).text_wrap(true),
            )
            .child(
                text_signal(address)
                    .text_size(13.)
                    .line_height(20.)
                    .text_wrap(true)
                    .px(12.)
                    .py(8.)
                    .rounded(8.)
                    .bg(CARD)
                    .selectable(true),
            )
            .child(
                row()
                    .mt(4.)
                    .gap(8.)
                    .justify_end()
                    .child(quiet(None, "Ouvrir quand même").on_click(go))
                    .child(primary(None, "Ne pas ouvrir").on_click(close.clone())),
            );
        ui::dialog("Lien trompeur", 440., cx, shown, close, content)
    })
}

/// An image that came with a mail.
pub fn picture(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let shown = with!([app] move || app.picture.get().is_some());
        let close = with!([app] move || { app.picture.set(None); });
        let title = with!([app] move || app.picture.get().map(|(name, _)| name).unwrap_or_default());
        let drawn =
            switch_or_none(with!([app] move || app.picture.get().map(|(name, image)| Seen(name, image))), |seen, _| {
                seen.map(|Seen(name, source)| image(name, source).w_full().h(540.).object_fit(ObjectFit::Contain))
            });
        let bar = row()
            .w_full()
            .h(48.)
            .pl(16.)
            .pr(8.)
            .items_center()
            .child(filling(text_signal(title).text_size(13.).font_weight(500).truncate()))
            .child(icon_button(icon(Icon::X, 16., MUTED), "Fermer", "Fermer (Échap)", close.clone()));
        let content = column().items_stretch().child(bar).child(div().p(16.).pt(0.).child(drawn));
        ui::dialog("Aperçu de l'image", 820., cx, shown, close, content)
    })
}

/// An image, equal to itself alone.
#[derive(Clone)]
struct Seen(String, Arc<zgx::image::ImageData>);

impl PartialEq for Seen {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.1, &other.1)
    }
}
