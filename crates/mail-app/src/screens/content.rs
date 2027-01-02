//! What a mail holds: its page or its text, and its files.
use super::reader::SIDE;
use crate::{
    app::{App, Peek},
    files, native,
    pen::WEIGHT,
    reply,
    sheet::Target,
    ui::{self, *},
    with,
};
use mail_data::{
    Bold, Message,
    text::{short_line, split_quote},
};
use mail_store::site;
use std::{cell::Cell, rc::Rc, sync::Arc};
use zgx::{
    actions::{Action, KeyBinding, Keymap, Keystroke},
    compose::prelude::*,
    input::{Key, Modifiers},
    style::ObjectFit,
};

/// Out of the page that has the keyboard.
struct Leave;

/// Between a page and the edges of the reader.
const EDGE_OF_PAGE: f32 = 16.;
/// What is shown of an address, which can be as long as its writer wants.
const LONGEST_ADDRESS: usize = 400;
/// How many files show at first: a mail can have thousands.
const FILES: usize = 30;

/// A mail that is only text.
pub fn plain(body: &str) -> View {
    text(reply::shortened(body)).text_size(15.).line_height(25.).text_wrap(true).selectable(true)
}

/// A draft, with its bold parts.
pub fn draft(body: &str, bold: &Bold) -> View {
    let text = reply::shortened(body);
    if bold.is_empty() {
        return plain(body);
    }
    let mut spans = Vec::new();
    let mut at = 0;
    for part in bold.within(0..text.len()).parts() {
        spans.push(text_span(&text[at..part.start]));
        spans.push(text_span(&text[part.clone()]).font_weight(WEIGHT));
        at = part.end;
    }
    spans.push(text_span(&text[at..]));
    rich_text().children(spans).text_size(15.).line_height(25.).text_wrap(true).selectable(true).into()
}

/// The same in a conversation: what it repeats of the mail above is folded.
pub fn folded(body: &str) -> View {
    let (said, quoted) = split_quote(body);
    if quoted.is_empty() {
        return plain(body);
    }
    let (said, quoted) = (said.trim_end().to_owned(), quoted.to_owned());
    component(move |cx| {
        let whole = cx.state(false);
        let label = text_signal(with!([whole] move || {
            if whole.get() { "Masquer le texte cité" } else { "Texte cité" }.to_owned()
        }));
        let more = ui::plain("Texte cité")
            .h(28.)
            .items_center()
            .child(label.text_size(13.).text_color(MUTED))
            .on_click(on_or_off(&whole));
        let quoted = switch_or_none(move || whole.get(), move |whole, _| whole.then(|| plain(&quoted).opacity(0.7)));
        column().w_full().gap(6.).items_start().child(plain(&said)).child(more).child(quoted.w_full())
    })
    .w_full()
}

/// Mails as their senders laid them out, with what to do about their images.
pub fn page(app: &App) -> View {
    let hidden = with!([app] move || app.sheet.held.get());
    let banner = switch_or_none(hidden, with!([app] move |hidden, _| hidden.then(|| banner(&app))));
    let pointed = with!([app] move || app.sheet.pointed());
    let pointed = switch_or_none(pointed, |address, _| address.map(|target| destination(&target)));
    let sheet = app.sheet.view().w_full().h_full().rounded(8.).overflow_hidden();
    let app = app.clone();
    let sheet = component(move |cx| {
        cx.retain(app.sheet.placed());
        // Until the blur is gone: over the page itself, there is none.
        cx.retain(app.runtime.effect(with!([app] move || {
            let (open, blurred) = (app.settings.with(Option::is_some), app.blurred.get());
            match open || blurred {
                true => app.sheet.freeze(with!([app] move || app.settings.with_untracked(Option::is_some))),
                false => app.sheet.thaw(),
            }
        })));
        let over = Rc::new(Cell::new(false));
        cx.retain(app.runtime.effect(with!([app, over] move || over.set(app.sheet.is_pointed()))));
        cx.retain(app.runtime.effect(with!([app] move || {
            if app.sheet.is_drawn() {
                native::on_back(with!([app, over] move || {
                    let taken = over.get();
                    if taken {
                        let app = app.clone();
                        app.tasks.clone().spawn(async move { app.go_further_back() });
                    }
                    taken
                }));
            }
        })));
        // Clicked, the page has the keyboard and keeps this key too.
        let escape = KeyBinding::new([Keystroke::new(Key::Escape, Modifiers::default())], Action::new(Leave));
        let keys = escape.map_or_else(|_| Keymap::new(), |escape| Keymap::new().bind(escape.reserved()));
        sheet.keymap(keys).on_action(with!([app] move |_: &Leave, event| {
            event.stop_propagation();
            app.escape();
        }))
    });
    column()
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_h(0.)
        .px(EDGE_OF_PAGE)
        .pt(12.)
        .pb(16.)
        .items_stretch()
        .child(banner)
        .child(
            overlay()
                .w_full()
                .flex_grow(1.)
                .flex_basis(0.)
                .min_h(0.)
                .child(sheet.w_full().h_full())
                .child(div().absolute().left(8.).bottom(8.).max_w(560.).pointer_events(false).child(pointed)),
        )
}

/// The images would tell the sender that the mail is read: only when asked.
fn banner(app: &App) -> View {
    let show = with!([app] move || app.show_images());
    row()
        .w_full()
        .h(34.)
        .px(SIDE - EDGE_OF_PAGE)
        .mt(-6.)
        .mb(6.)
        .gap(8.)
        .shrink_0()
        .items_center()
        .child(icon(Icon::Image, 15., FAINT))
        .child(muted("Images bloquées", 13.).truncate().min_w(0.))
        .child(quiet(None, "Afficher les images ?").on_click(show))
}

/// A site with its end always in sight: that is where its owner is.
fn end_of(site: &str) -> String {
    const MOST: usize = 48;
    let count = site.chars().count();
    if count <= MOST { site.to_owned() } else { format!("…{}", site.chars().skip(count - MOST).collect::<String>()) }
}

/// Where the link under the pointer leads: the site first, which the rest of
/// the address could hide.
fn destination(target: &Target) -> View {
    let (site, address) = match target {
        Target::Site(url) | Target::Lying(url) => (site(url).map(|site| end_of(&site)), url),
        Target::Mail(address) => (None, address),
        // Nothing is said of the page's own.
        _ => return div(),
    };
    row()
        .px(10.)
        .h(26.)
        .items_center()
        .rounded(6.)
        .bg(CARD)
        .border_1()
        .border_color(EDGE)
        .gap(8.)
        .when_some(site, |view, site| view.child(text(site).text_size(12.).font_weight(600).shrink_0()))
        .child(text(short_line(address, LONGEST_ADDRESS)).text_size(12.).text_color(MUTED).truncate().min_w(0.))
}

/// The files of a mail: a click opens one, the arrow saves it.
pub fn files(app: &App, message: &Rc<Message>) -> View {
    let (app, message) = (app.clone(), message.clone());
    component(move |cx| {
        let count = message.attachments.len();
        let most = cx.state(FILES);
        let one = with!([message] move |at: usize| {
            let file = &message.attachments[at];
            let (id, name) = (message.id.clone(), files::safe_name(&file.name));
            let open = plain_button(&format!("Ouvrir {name}"))
                .h(28.)
                .px(8.)
                .gap(8.)
                .items_center()
                .rounded(6.)
                .child(
                    row()
                        .child(text(files::parted(&name).0.to_owned()).text_size(13.).truncate().max_w(260.))
                        .child(text(files::parted(&name).1.to_owned()).text_size(13.).shrink_0()),
                )
                .child(text(weight(file.bytes)).text_size(12.).text_color(FAINT).shrink_0());
            let open = tinted(open, fade(RAISED, 0.), RAISED)
                .on_click(with!([app, id, name] move || app.open_file(&id, at, name.clone())));
            let save = with!([app] move || app.ask_where_to_save(&id, at, name.clone()));
            let save = square_button(icon(Icon::Download, 14., FAINT), 28., "Enregistrer", "Enregistrer", save);
            row().items_center().child(open).child(save)
        });
        let names = switch(
            with!([most] move || most.get().min(count)),
            with!([most] move |shown, _| {
                let more = with!([most] move || { most.update(|most| *most += FILES); });
                row().gap(8.).flex_wrap().children((0..shown).map(&one).collect::<Vec<_>>()).when(shown < count, |view| {
                    view.child(quiet(None, &format!("Et {} de plus", count - shown)).on_click(more))
                })
            }),
        );
        row()
            .w_full()
            .gap(4.)
            .child(row().h(28.).items_center().child(icon(Icon::Clip, 15., MUTED)))
            .child(filling(names))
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
        let place = with!([app] move || app.doubt.get().and_then(|address| site(&address)).unwrap_or_default());
        let address = with!([app] move || short_line(&app.doubt.get().unwrap_or_default(), LONGEST_ADDRESS));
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
                muted("Son texte annonce un autre site. Il mène en fait sur :", 13.).line_height(20.).text_wrap(true),
            )
            .child(text_signal(place).text_size(17.).font_weight(600).line_height(24.).text_wrap(true))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trial::Trial;

    #[test]
    fn the_site_of_a_link_shows_by_itself() {
        let here = Trial::new();
        let words = |view: View| here.laid_out(560., view);
        let target = Target::Lying("https://un-nom@www.boutique.example/panier?page=2".into());
        let texts = words(destination(&target));
        assert_eq!(texts[0].0, "www.boutique.example");
        assert!(texts[0].1.width > 60. && texts[1].1.x > texts[0].1.x + texts[0].1.width, "{texts:?}");

        // The end of a site says whose it is, however long the rest.
        let long = format!("https://{}boutique.example/{}", "un.".repeat(40), "a".repeat(3000));
        let texts = words(destination(&Target::Site(long)));
        assert!(texts[0].0.starts_with('…') && texts[0].0.ends_with(".boutique.example"), "{}", texts[0].0);
        assert!(texts[1].0.chars().count() <= LONGEST_ADDRESS + 1);
        assert!(texts[0].1.x + texts[0].1.width <= 560., "{:?}", texts[0].1);

        here.app.doubt.set(Some("https://un-nom@www.boutique.example/panier".into()));
        let texts = words(doubt(&here.app));
        assert!(texts.iter().any(|(text, _)| text == "www.boutique.example"), "{texts:?}");
    }
}
