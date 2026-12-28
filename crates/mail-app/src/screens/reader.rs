//! The mail open, and what can be done with it.
use super::{
    content,
    list::{Offer, Offered, for_mail, subject},
    shell::title_strip,
    sidebar::{account_mark, place_icon},
    write,
};
use crate::{
    app::{App, Peek, Shown},
    clock,
    conversation::Opened,
    menu::{Item, entry, on_right_click},
    motion::{QUICK, watch_pointer, while_on},
    ui::*,
    with,
};
use mail_data::{Message, Place, Role, text::short_line};
use std::{cell::RefCell, collections::HashSet, rc::Rc, time::Duration};
use zgx::{
    compose::{NodeHandle, RowAlign, ScrollIntoView, prelude::*},
    platform::PlatformService,
    scene::Insets,
    theme::mix,
};

/// Between the mail and the list: the icons above start there too.
pub const SIDE: f32 = 36.;

/// Of the names of those a mail went to, what is shown.
const MOST_NAMED: usize = 4_000;
/// How long a mail just shown takes to have its place.
const PLACED: Duration = Duration::from_millis(30);

pub fn reader(app: &App) -> View {
    let pane = switch(
        with!([app] move || (app.writing.get(), app.marked.with(|marked| !marked.is_empty()))),
        with!([app] move |(writing, marking), cx| match writing {
            Some(Shown(writing)) => write::pane(&app, &writing, cx),
            None if marking => together(&app),
            None => reading(&app),
        }),
    );
    let pane = pane.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.);
    filling(column().h_full().items_stretch().child(title_strip()).child(pane))
}

/// What can be done with the mails chosen together.
fn together(app: &App) -> View {
    let count = with!([app] move || match app.whole(&app.chosen()).len().max(app.marked.with(HashSet::len)) {
        1 => "1 mail sélectionné".to_owned(),
        count => format!("{} mails sélectionnés", thousands(count)),
    });
    let offered = switch(
        with!([app] move || Offered::of(&app, &app.chosen())),
        with!([app] move |offered, _| {
            let line = |(symbol, label, hint, act): Offer| {
                plain(label)
                    .w_full()
                    .h(38.)
                    .px(12.)
                    .gap(12.)
                    .rounded(8.)
                    .items_center()
                    .hover(|s| s.bg(RAISED))
                    .child(icon(symbol, 16., MUTED))
                    .child(filling(text(label).text_size(13.5)))
                    .child(keys(hint))
                    .on_click(with!([app] move || app.with_chosen(act)))
            };
            column().w_full().items_stretch().children(offered.offers().into_iter().map(line).collect::<Vec<_>>())
        }),
    );
    let none = plain("Tout désélectionner")
        .w_full()
        .h(38.)
        .px(12.)
        .gap(12.)
        .rounded(8.)
        .items_center()
        .hover(|s| s.bg(RAISED))
        .child(icon(Icon::X, 16., MUTED))
        .child(filling(text("Tout désélectionner").text_size(13.5).text_color(MUTED)))
        .child(keys("Échap"))
        .on_click(with!([app] move || app.unmark()));
    column().flex_grow(1.).flex_basis(0.).min_h(0.).px(24.).items_center().justify_center().child(
        column()
            .w_full()
            .max_w(320.)
            .items_stretch()
            .child(text_signal(count).text_size(20.).font_weight(600).letter_spacing(-0.4).pl(12.).mb(14.))
            .child(offered)
            .child(div().h(1.).mx(12.).my(6.).bg(BORDER))
            .child(none),
    )
}

fn reading(app: &App) -> View {
    column().flex_grow(1.).flex_basis(0.).min_h(0.).items_stretch().child(
        switch(
            with!([app] move || {
                let opened = app.opened.get();
                let place = opened.is_none().then(|| app.place.get());
                (opened, place)
            }),
            with!([app] move |(opened, place), cx| match opened {
                Some(opened) if opened.is_conversation() => exchange(&app, &opened),
                Some(opened) => open(&app, &opened, cx),
                None => {
                    let place = place.unwrap_or(Place::Everywhere);
                    empty(place_icon(place), "Aucun mail ouvert", "Les flèches ↑ et ↓ parcourent la liste.")
                }
            }),
        )
        .flex_col()
        .items_stretch()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_h(0.)
        .w_full(),
    )
}

fn open(app: &App, opened: &Rc<Opened>, cx: &mut Context) -> View {
    let message = opened.latest();
    let is_draft = message.folder == Role::Drafts;
    let actions = match is_draft {
        true => row().child(
            primary(Some(Icon::Pencil), "Modifier").on_click(with!([app] move || app.with_current(App::edit_draft))),
        ),
        false => answers(app, opened),
    };
    let head = |view: View| view.child(heading(&message.subject)).child(people(app, message));
    if let (Some(page), Some(content)) = (&message.page, opened.content()) {
        app.sheet.show(content, page.remote && app.preferences.always_images.get_untracked());
        let bar = toolbar(app, is_draft, opened.has_others);
        let top = head(column().w_full().px(SIDE).pt(22.).items_stretch())
            .when(!message.attachments.is_empty(), |view| view.child(content::files(app, message).mb(14.)));
        let top = column().w_full().shrink_0().items_start().child(readable(app, top));
        let (app, message, is_remote) = (app.clone(), message.clone(), page.remote);
        // The text, where nothing can show the page.
        let broken = with!([app] move || app.sheet.broken.get());
        let body = switch(broken, move |broken, cx| match broken {
            false => content::page(&app, is_remote),
            true => scroll(cx.state(0.))
                .scrollbar_style(edge_bar())
                .w_full()
                .flex_grow(1.)
                .flex_basis(0.)
                .child(readable(&app, content::plain(&message.body).px(SIDE).pb(56.))),
        });
        return column()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_h(0.)
            .items_stretch()
            .child(bar)
            .child(top)
            .child(body.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.));
    }
    let content = head(column().w_full().px(SIDE).pt(22.).pb(56.).items_stretch())
        .child(content::draft(&message.body, &message.bold))
        .when(!message.attachments.is_empty(), |view| view.child(content::files(app, message).mt(28.)))
        .child(div().h(1.).mt(32.).mb(22.).bg(BORDER))
        .child(actions);
    let body = scroll(cx.state(0.))
        .scrollbar_style(edge_bar())
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .child(column().w_full().items_start().child(readable(app, content)));
    column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_h(0.)
        .items_stretch()
        .child(toolbar(app, is_draft, opened.has_others))
        .child(body)
}

/// Under what is read, to go on from it: an answer to the latest mail.
fn answers(app: &App, opened: &Opened) -> View {
    let on = |button: View, act: fn(&App, &Message)| {
        let latest = opened.latest();
        button.on_click(with!([app, latest] move || act(&app, &latest)))
    };
    row()
        .gap(8.)
        .flex_wrap()
        .child(on(primary(Some(Icon::Reply), "Répondre"), App::answer_to))
        .when(opened.has_others, |view| {
            view.child(on(quiet(Some(Icon::ReplyAll), "Répondre à tous"), App::answer_all_to))
        })
        .child(on(quiet(Some(Icon::Forward), "Transférer"), App::forward_on))
}

fn heading(words: &str) -> View {
    text(subject(words))
        .heading(1)
        .text_size(26.)
        .font_weight(600)
        .letter_spacing(-0.6)
        .line_height(33.)
        .text_wrap(true)
        .selectable(true)
}

/// The mails of a conversation, one after the other.
fn exchange(app: &App, opened: &Rc<Opened>) -> View {
    let latest = opened.latest();
    let account = app.line(latest.id.account).filter(|_| app.several());
    let count = row()
        .pt(8.)
        .pb(18.)
        .gap(7.)
        .items_center()
        .when_some(account, |view, line| view.child(account_mark(line, 13.)))
        .child(muted(format!("{} mails", thousands(opened.count())), 13.));
    // The first one began it: those after say « Re: ».
    let words = &opened.messages[0].subject;
    let top = column().w_full().px(SIDE).pt(22.).items_stretch().child(heading(words)).child(count);
    let top = column().w_full().shrink_0().items_stretch().child(readable(app, top)).child(fresh(app));
    let content = opened.content();
    let has_page = content.is_some();
    if let Some(content) = content {
        app.sheet.show(content, opened.is_remote() && app.preferences.always_images.get_untracked());
    }
    let body = switch(
        with!([app] move || has_page && !app.sheet.broken.get()),
        with!([app, opened] move |has_page, cx| match has_page {
            true => content::page(&app, opened.is_remote()),
            false => mails(&app, &opened, cx),
        }),
    );
    column()
        .flex_grow(1.)
        .flex_basis(0.)
        .min_h(0.)
        .items_stretch()
        .child(toolbar(app, false, opened.has_others))
        .child(top)
        .child(body.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.))
}

/// Mails came while the conversation was read: they show when asked.
fn fresh(app: &App) -> View {
    let count = with!([app] move || app.fresh.get());
    switch_or_none(
        count,
        with!([app] move |count, _| {
            let words = match count {
                0 => return None,
                1 => "1 nouveau mail dans cette conversation".to_owned(),
                count => format!("{} nouveaux mails dans cette conversation", thousands(count)),
            };
            let show = with!([app] move || app.show_fresh());
            Some(
                row()
                    .w_full()
                    .h(34.)
                    .px(SIDE)
                    .mb(14.)
                    .gap(12.)
                    .items_center()
                    .child(filling(text(words).text_size(13.).truncate()))
                    .child(quiet(None, "Afficher").mr(-14.).on_click(show)),
            )
        }),
    )
    .w_full()
}

/// The mails of a conversation that are only text, or whose pages cannot show.
fn mails(app: &App, opened: &Rc<Opened>, cx: &mut Context) -> View {
    let first = opened.first;
    let one = |at: usize| {
        let message = &opened.messages[at];
        let (who, to) = opened.people(at);
        let answer = plain("Répondre")
            .h(24.)
            .shrink_0()
            .items_center()
            .child(muted("Répondre", 13.))
            .on_click(with!([app, message] move || app.answer_to(&message)));
        let head = row()
            .w_full()
            .gap(10.)
            .items_center()
            .child(text(who).text_size(14.).font_weight(600).truncate().min_w(0.).tooltip(message.from.address.clone()))
            .child(filling(muted(to, 13.).truncate()))
            .child(answer)
            .child(
                text(clock::medium(message.date))
                    .text_size(12.5)
                    .text_color(FAINT)
                    .shrink_0()
                    .tooltip(clock::long(message.date)),
            );
        // Nothing is above the oldest: what it repeats shows.
        let is_oldest = opened.earlier + at == 0;
        let body = if is_oldest { content::plain(&message.body) } else { content::folded(&message.body) };
        column()
            .w_full()
            .pt(if at == 0 { 0. } else { 18. })
            .pb(24.)
            .gap(10.)
            .items_stretch()
            .when(at > 0, |view| view.border_edges(Insets { top: 1., ..Default::default() }).border_color(BORDER))
            .child(head)
            .child(body)
            .when(!message.attachments.is_empty(), |view| view.child(content::files(app, message).mt(10.)))
            .when(at == first && at > 0, |view| {
                view.on_mount(with!([app] move |node: NodeHandle| {
                    // Once it has its place.
                    app.tasks.spawn(async move {
                        zgx::timer::sleep(PLACED).await;
                        node.scroll_into_view(ScrollIntoView { block: RowAlign::Start, ..Default::default() });
                    });
                }))
            })
    };
    let earlier = (opened.earlier > 0).then(|| {
        quiet(None, &opened.earlier_words()).ml(-14.).mb(10.).on_click(with!([app] move || app.show_earlier()))
    });
    let mails = column()
        .w_full()
        .px(SIDE)
        .pb(56.)
        .items_start()
        .when_some(earlier, |view, earlier| view.child(earlier))
        .children((0..opened.messages.len()).map(one).collect::<Vec<_>>())
        .child(div().w_full().h(1.).mb(22.).bg(BORDER))
        .child(answers(app, opened));
    scroll(cx.state(0.))
        .scrollbar_style(edge_bar())
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
        .child(column().w_full().items_start().child(readable(app, mails)))
}

fn toolbar(app: &App, is_draft: bool, has_others: bool) -> View {
    let put_away = with!([app] move || {
        app.current().is_some_and(|mail| matches!(mail.folder, Role::Archive | Role::Trash | Role::Spam))
    });
    let account = with!([app] move || app.current().map(|mail| mail.id.account));
    let can_archive = with!([app] move || {
        let is_filed = app.current().is_some_and(|mail| matches!(mail.folder, Role::Own(_)));
        !is_filed && app.has(Role::Archive, account())
    });
    let archive = switch_or_none(
        move || (put_away(), can_archive()),
        with!([app] move |(away, can_archive): (bool, bool), _| {
            if !away && !can_archive {
                return None;
            }
            let (symbol, label, hint) = match away {
                true => (Icon::Back, "Remettre en réception", "Remettre en réception (E)"),
                false => (Icon::Archive, "Archiver", "Archiver (E)"),
            };
            Some(icon_button(icon(symbol, 17., MUTED), label, hint, with!([app] move || app.with_chosen(App::archive))))
        }),
    );
    let delete = icon_button(
        icon(Icon::Trash, 17., MUTED),
        "Supprimer",
        "Supprimer (Suppr)",
        with!([app] move || app.with_chosen(App::delete)),
    );
    let seen = switch(
        with!([app] move || app.current().is_none_or(|mail| mail.seen)),
        with!([app] move |seen, _| {
            let (symbol, label, hint) = match seen {
                true => (Icon::Mail, "Marquer comme non lu", "Marquer comme non lu (U)"),
                false => (Icon::MailOpen, "Marquer comme lu", "Marquer comme lu (U)"),
            };
            icon_button(icon(symbol, 17., MUTED), label, hint, with!([app] move || app.with_chosen(App::toggle_seen)))
        }),
    );
    let star = switch(
        with!([app] move || app.current().is_some_and(|mail| mail.starred)),
        with!([app] move |starred, _| {
            let (symbol, label, hint) = match starred {
                true => (icon_filled(Icon::Star, 17., TEXT), "Ne plus suivre", "Ne plus suivre (S)"),
                false => (icon(Icon::Star, 17., MUTED), "Suivre", "Suivre (S)"),
            };
            icon_button(symbol, label, hint, with!([app] move || app.with_chosen(App::toggle_star)))
        }),
    );
    let block = switch_or_none(
        with!([app] move || {
            let received = app.current().is_some_and(|mail| mail.folder == Role::Inbox);
            received.then(|| app.listed() == Place::Blocked)
        }),
        with!([app] move |blocked: Option<bool>, _| {
            let (symbol, label, hint) = match blocked? {
                true => (Icon::Unblock, "Débloquer l'expéditeur", "Débloquer l'expéditeur (B)"),
                false => (Icon::Block, "Bloquer l'expéditeur", "Bloquer l'expéditeur (B)"),
            };
            Some(icon_button(icon(symbol, 17., MUTED), label, hint, with!([app] move || app.with_current(App::block))))
        }),
    );
    // A mail that is only text has no colours of its own.
    let colours = switch_or_none(
        with!([app] move || {
            let has_page = app.opened.with(|opened| opened.as_ref().is_some_and(|opened| opened.has_page()));
            (has_page && !app.sheet.broken.get()).then(|| app.sheet.original.get())
        }),
        with!([app] move |original: Option<bool>, _| {
            let original = original?;
            let (symbol, label) = match original {
                true => (Icon::Dark, "Remettre en fond sombre"),
                false => (Icon::Light, "Voir l'original"),
            };
            let turn = with!([app] move || app.sheet.show_original(!original));
            Some(icon_button(icon(symbol, 17., MUTED), label, label, turn))
        }),
    );
    row()
        .w_full()
        .h(42.)
        // The first icon, not its button, is over the text.
        .pl(SIDE - 8.)
        .pr(16.)
        .gap(4.)
        .shrink_0()
        .items_center()
        .when(!is_draft, |view| view.child(archive))
        .child(delete)
        .when(!is_draft, |view| view.child(seen))
        .child(star)
        .when(!is_draft, |view| view.child(block))
        .child(div().flex_grow(1.))
        .child(colours)
        .when(!is_draft, |view| {
            let reply = with!([app] move || app.with_current(App::reply));
            let forward = with!([app] move || app.with_current(App::forward));
            let reply_all = with!([app] move || app.with_current(App::reply_all));
            view.child(icon_button(icon(Icon::Reply, 17., MUTED), "Répondre", "Répondre (R)", reply))
                .when(has_others, |view| {
                    let icon = icon(Icon::ReplyAll, 17., MUTED);
                    view.child(icon_button(icon, "Répondre à tous", "Répondre à tous (A)", reply_all))
                })
                .child(icon_button(icon(Icon::Forward, 17., MUTED), "Transférer", "Transférer (F)", forward))
        })
}

/// The mail itself. A right click copies what is selected, then offers what the
/// list offers for it.
fn readable(app: &App, content: View) -> View {
    let app = app.clone();
    component(move |cx| {
        let platform = cx.try_service::<PlatformService>();
        let node: Rc<RefCell<Option<NodeHandle>>> = Rc::default();
        let content =
            content.selectable(true).on_mount(with!([node] move |mounted| *node.borrow_mut() = Some(mounted)));
        on_right_click(content, move || {
            let ui = node.borrow().as_ref().and_then(NodeHandle::ui);
            let mut items = Vec::new();
            if let (Some(ui), Some(platform)) = (ui, platform.clone())
                && !ui.selected_text().is_empty()
            {
                items.push(entry(Icon::Copy, "Copier le texte", "Ctrl C", move || {
                    ui.copy_selection(&platform);
                }));
                items.push(Item::Rule);
            }
            app.with_current(|app, mail| items.extend(for_mail(app, mail)));
            items
        })
    })
    .w_full()
}

/// From whom, to whom and when.
fn people(app: &App, message: &Message) -> View {
    // The address always has its place, under a name too long for both: the
    // name is only what they say.
    let named = row()
        .gap_x(8.)
        .flex_wrap()
        .items_center()
        .child(text(message.from.name.clone()).text_size(14.).font_weight(600).truncate().min_w(0.).max_w(280.))
        .child(row().min_w(0.).child(copied(app, &message.from.address)));
    let name = row().w_full().gap(8.).items_start().child(filling(named)).child(
        text(clock::medium(message.date))
            .text_size(12.5)
            .text_color(FAINT)
            .shrink_0()
            .tooltip(clock::long(message.date)),
    );
    let to = if message.to.trim().is_empty() {
        "Sans destinataire".into()
    } else {
        format!("À {}", short_line(&message.to, MOST_NAMED))
    };
    let copies = [("Cc", &message.cc), ("Cci", &message.bcc)].into_iter().filter(|(_, line)| !line.trim().is_empty());
    let copies = copies.map(|(label, line)| unrolled(format!("{label} {}", short_line(line, MOST_NAMED))));
    let account = app.line(message.id.account).filter(|_| app.several());
    column().w_full().pt(16.).pb(26.).gap(5.).items_stretch().child(name).child(
        row()
            .w_full()
            .gap(7.)
            .items_start()
            .when_some(account, |view, line| view.child(account_mark(line, 13.).h(20.)))
            .child(filling(column().items_stretch().gap(3.).child(unrolled(to)).children(copies.collect::<Vec<_>>()))),
    )
}

/// Words on one line, that a click shows whole and back.
fn unrolled(words: String) -> View {
    component(move |cx| {
        let whole = cx.state(false);
        let shown = switch(
            with!([whole] move || whole.get()),
            with!([words] move |whole, _| {
                let line = muted(words.clone(), 13.).line_height(20.);
                if whole { line.text_wrap(true) } else { line.truncate() }
            }),
        );
        plain(words)
            .w_full()
            .rounded(4.)
            .justify_start()
            .child(shown.flex_col().items_stretch().w_full().min_w(0.))
            .on_click(move || {
                whole.update(|whole| *whole = !*whole);
            })
    })
    .w_full()
}

/// An address that a click copies.
fn copied(app: &App, address: &str) -> View {
    let (app, address) = (app.clone(), address.to_owned());
    component(move |cx| {
        let over = cx.state(false);
        let part = while_on(cx, QUICK, &over);
        let words = text(address.clone())
            .text_size(13.)
            .truncate()
            .min_w(0.)
            .reactive_style(with!([part] move || Styles::new().text_color(mix(FAINT, TEXT, part.get()))));
        let symbol = row()
            .shrink_0()
            .child(icon(Icon::Copy, 13., TEXT))
            .reactive_style(move || Styles::new().opacity(part.get()));
        plain("Copier l'adresse")
            .min_w(0.)
            .gap(6.)
            .items_center()
            .rounded(4.)
            .child(words)
            .child(symbol)
            .on_event(watch_pointer(over))
            .on_click(move || app.copy(&address))
            .tooltip("Copier l'adresse")
    })
    .min_w(0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trial::Trial;
    use mail_data::{MailId, Person};

    #[test]
    fn the_longest_name_leaves_its_address_in_sight() {
        let here = Trial::new();
        let address = "contact@courrier.example";
        let message = Message {
            id: MailId { account: 1, local: "x".into() },
            folder: Role::Inbox,
            from: Person { name: "Marie Durand ".repeat(30), address: address.into() },
            to: "moi@boite.example".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: String::new(),
            date: 1_798_100_000,
            body: String::new(),
            page: None,
            bold: Default::default(),
            attachments: Vec::new(),
            files: Vec::new(),
            reply_to: Vec::new(),
            went_to: Vec::new(),
            copied_to: Vec::new(),
            answers: None,
            instead_of: None,
        };
        // The first in the smallest window, the last in a large one.
        const WIDE: f32 = 760.;
        for width in [228., 420., WIDE] {
            let texts = here.laid_out(width, people(&here.app, &message));
            let place = |text: &str| texts.iter().find(|(shown, _)| shown == text).expect("montré").1;
            let (name, address) = (place(&message.from.name), place(address));
            assert!((80. ..=280.).contains(&name.width), "{name:?}");
            assert!(address.x >= name.x + name.width || address.y >= name.y + name.height, "{name:?} {address:?}");
            assert!(address.width >= 80. && address.x + address.width <= width, "{address:?}");
            assert!(width < WIDE || address.width > 140., "{address:?}");
        }
    }
}
