//! The mails of a folder or of a search, under the search field.
use super::{
    request,
    shell::title_strip,
    sidebar::{account_mark, place_icon, place_name, role_name},
};
use crate::{
    app::App,
    clock,
    menu::{self, Item, entry, on_right_click},
    motion::{on_hover, watch_pointer},
    reply,
    ui::*,
    with,
};
use mail_data::{Found, Place, Role, Search, Summary, Thread, text::fold};
use std::{cell::Cell, collections::HashSet, sync::Arc};
use zgx::{
    compose::{Placement, PlacementEdge, PlacementSide, Tooltip, VariableHeights, prelude::*, variable_virtual_list},
    input::{EventContext, InputEvent},
    reactive::Signal,
    scene::{Color, Insets},
    semantics::Role as Semantic,
    theme::mix,
};

const WIDTH: f32 = 388.;
/// Multiples of 4, as all that is above the list: whole pixels at 125, 150 and
/// 175 %. Elsewhere a line falls between two pixels, and one in two is blurred.
const HEIGHT: f32 = 84.;
const TITLE_HEIGHT: f32 = 44.;
/// Before the words of a mail: the dot of the unread, and what is done most.
const SIDE: f32 = 34.;
const DOT: f32 = 7.;
/// The side of what can be pressed there.
const PRESS: f32 = 26.;
const LEFT: Placement = Placement { side: PlacementSide::Left, align: PlacementEdge::Center, offset: 4. };
/// Under each mail and each day, from one side of the list to the other.
const UNDER: Insets = Insets { top: 0., right: 0., bottom: 1., left: 0. };
/// The sender of a mail already read, and the days.
const READ: Color = Color(205, 205, 205, 255);
/// What such a mail is about.
const READ_SUBJECT: Color = Color(178, 178, 178, 255);
/// The first words and the time: small, so lighter than `FAINT`.
const DETAIL: Color = Color(152, 152, 152, 255);

pub fn list(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // What is typed or filtered is listed at once.
        let first = Cell::new(true);
        cx.retain(app.runtime.effect(with!([app] move || {
            app.query.with(|_| ());
            app.unread_only.get();
            if !first.replace(false) {
                app.runtime.untracked(|| app.relist());
            }
        })));
        let content = switch(
            // The last one, for what an empty list says.
            with!([app] move || (app.loaded.get(), app.items.with(Vec::is_empty), app.starting())),
            with!([app] move |(loaded, none, _), _| match (loaded, none) {
                (false, _) => div(),
                (true, true) => nothing(&app),
                (true, false) => mails(&app),
            }),
        );
        column()
            .w(WIDTH)
            .h_full()
            .shrink_0()
            .items_stretch()
            .border_edges(Insets { right: 1., ..Default::default() })
            .border_color(BORDER)
            .child(title_strip())
            .child(search_field(&app))
            .child(head(&app))
            .child(request::waiting(&app))
            .child(content.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.))
    })
}

fn search_field(app: &App) -> View {
    const LABEL: &str = "Rechercher dans tous les mails";
    let field = text_input(LABEL, app.query.clone())
        .placeholder(LABEL)
        .placeholder_color(FAINT)
        .apply(bare_field)
        .text_size(13.)
        .on_mount(with!([app] move |node| *app.search.borrow_mut() = Some(node)))
        .on_event(with!([app] move |event: &mut EventContext| match event.event {
            InputEvent::Focus => app.searching.set(true),
            InputEvent::Blur => app.searching.set(false),
            _ => {}
        }))
        .apply(menu::editing);
    let end = switch(
        with!([app] move || app.query.with(String::is_empty)),
        with!([app] move |empty, _| match empty {
            true => keys("Ctrl K"),
            false => plain("Effacer la recherche")
                .size(20., 20.)
                .items_center()
                .justify_center()
                .child(icon(Icon::X, 14., MUTED))
                .on_click(with!([app] move || app.clear_search())),
        }),
    );
    row()
        .h(34.)
        .mx(12.)
        .mt(4.)
        .px(10.)
        .gap(8.)
        .shrink_0()
        .items_center()
        .rounded(8.)
        .bg(CARD)
        .child(icon(Icon::Search, 15., FAINT))
        .child(filling(field))
        .child(end.shrink_0())
}

/// Over the mails: what they are, or what can be done with those chosen together.
fn head(app: &App) -> View {
    switch(
        with!([app] move || app.marked.with(|marked| !marked.is_empty())),
        with!([app] move |marking, _| if marking { chosen(&app) } else { title(&app) }),
    )
    .w_full()
    .shrink_0()
}

/// How many mails are chosen, and what can be done with them. The mail open
/// stays where it is.
fn chosen(app: &App) -> View {
    let count = with!([app] move || match app.whole(&app.chosen()).len().max(app.marked.with(HashSet::len)) {
        1 => "1 sélectionné".to_owned(),
        count => format!("{} sélectionnés", thousands(count)),
    });
    let button = |symbol: View, label: &str, keys: &str, click: Box<dyn Fn()>| {
        square_button(symbol, 30., label, &format!("{label} ({keys})"), click)
    };
    let offered = switch(
        with!([app] move || Offered::of(&app, &app.chosen())),
        with!([app] move |offered, _| {
            let one = |(symbol, label, keys, act): Offer| {
                let symbol = match symbol {
                    Icon::Star if offered.starred => icon_filled(symbol, 16., TEXT),
                    _ => icon(symbol, 16., MUTED),
                };
                button(symbol, label, keys, Box::new(with!([app] move || app.with_chosen(act))))
            };
            row().gap(2.).items_center().children(offered.offers().into_iter().map(one).collect::<Vec<_>>())
        }),
    );
    let none =
        button(icon(Icon::X, 16., MUTED), "Tout désélectionner", "Échap", Box::new(with!([app] move || app.unmark())));
    row()
        .w_full()
        .h(50.)
        .pt(6.)
        .pl(20.)
        .pr(12.)
        .gap(2.)
        .items_center()
        .child(filling(text_signal(count).text_size(15.).font_weight(600).letter_spacing(-0.2).truncate()))
        .child(offered.shrink_0())
        .child(none)
}

/// What is listed, how many or of which account, and the unread filter.
fn title(app: &App) -> View {
    let count = with!([app] move || {
        let only = app.only.get().filter(|_| app.listed() != Place::Everywhere);
        match (app.lines.iter().find(|line| Some(line.number) == only), app.count_listed()) {
            (Some(line), _) => line.owner.address.clone(),
            (None, 1) => "1 mail".to_owned(),
            (None, count) => format!("{} mails", thousands(count)),
        }
    });
    let on = with!([app] move || app.unread_only.get());
    let filter = plain("Non lus")
        .h(26.)
        .px(10.)
        .shrink_0()
        .rounded(13.)
        .items_center()
        .reactive_style(with!([on] move || match on() {
            true => Styles::new().bg(PRIMARY).text_color(ON_PRIMARY),
            false => Styles::new().text_color(MUTED),
        }))
        .pressed_when(on)
        .child(text("Non lus").text_size(12.).font_weight(500))
        .on_click(on_or_off(&app.unread_only));
    row()
        .w_full()
        .h(50.)
        .pt(6.)
        .pl(20.)
        .pr(14.)
        .gap(8.)
        .shrink_0()
        .items_center()
        .child(
            text_signal(with!([app] move || place_name(app.listed()).to_owned()))
                .text_size(17.)
                .font_weight(600)
                .letter_spacing(-0.3),
        )
        .child(filling(text_signal(count).text_size(13.).text_color(DETAIL).truncate()))
        .child(filter)
}

fn nothing(app: &App) -> View {
    app.runtime.untracked(|| match (app.listed(), app.unread_only.get()) {
        (Place::Everywhere, _) => {
            empty(Icon::Search, "Aucun résultat", "Essaie un autre mot, ou précise :\nde:léa, objet:devis, pj:facture")
        }
        (_, true) => empty(Icon::MailOpen, "Tout est lu", "Il n'y a aucun mail non lu ici."),
        _ if app.starting() => {
            empty(Icon::Inbox, "Réception des mails", "La première fois peut prendre quelques minutes.")
        }
        (Place::Folder(Role::Own(_)), _) if !app.preferences.period.get().is_everything() => {
            let about = format!("Rien ici sur la période choisie : {}.", app.preferences.period.get().name());
            empty(Icon::Folder, "Aucun mail", &about)
        }
        (place, false) => empty(place_icon(place), "Aucun mail", "Ce dossier est vide."),
    })
}

/// A line of the list.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Row {
    /// The day of the mails under it, or where a search finds them.
    Title(&'static str),
    /// `mixed`: the mails of several accounts are listed, and each says its own.
    /// `sought`: the search that found it by its text, to show where.
    /// `talk`: of a conversation, who else is in it, and its count of mails.
    Mail { mail: Arc<Summary>, mixed: bool, sought: Option<Arc<Search>>, talk: Option<Arc<Talk>> },
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Talk {
    who: String,
    count: usize,
}

impl Talk {
    fn new(line: &Summary, thread: &Thread, own: &str) -> Self {
        let mut known = HashSet::new();
        let received = thread.all.iter().rev().filter(|mail| !reply::is_sent(mail.folder, &mail.from.address, own));
        let others = received.map(|mail| &mail.from);
        let others: Vec<_> = others
            .filter(|from| known.insert(fold(&from.address)))
            .map(|from| if from.name.trim().is_empty() { &*from.address } else { &*from.name })
            .collect();
        let who = if others.is_empty() || line.folder == Role::Sent { who(line) } else { others.join(", ") };
        Self { who, count: thread.all.len() }
    }
}

/// Where each day begins among the mails, the latest being the first.
fn by_day(mails: &[Arc<Summary>], days: &[(i64, &'static str)]) -> Vec<(usize, &'static str)> {
    let mut at = 0;
    let mut starts = Vec::new();
    for (from, name) in days {
        let end = at + mails[at..].partition_point(|mail| mail.date >= *from);
        if end > at {
            starts.push((at, *name));
        }
        at = end;
    }
    starts
}

/// The mails, each part under its title.
fn rows(mails: &[Arc<Summary>], parts: &[(usize, &'static str)], mixed: bool) -> Vec<Row> {
    let mut rows = Vec::with_capacity(mails.len() + parts.len());
    let mut parts = parts.iter().peekable();
    for (at, mail) in mails.iter().enumerate() {
        while let Some((_, name)) = parts.next_if(|(start, _)| *start <= at) {
            rows.push(Row::Title(name));
        }
        rows.push(Row::Mail { mail: mail.clone(), mixed, sought: None, talk: None });
    }
    rows
}

/// What is over the mails found there.
fn found_name(found: Found) -> &'static str {
    match found {
        Found::People => "Personnes",
        Found::Subject => "Objet",
        Found::Text => "Contenu du mail",
        Found::Near => "Orthographe proche",
    }
}

/// Has the mails found by their text show where.
fn show_passages(rows: &mut [Row], search: &Arc<Search>) {
    let text = Row::Title(found_name(Found::Text));
    let start = rows.iter().position(|row| *row == text).map_or(rows.len(), |at| at + 1);
    for row in &mut rows[start..] {
        let Row::Mail { sought, .. } = row else { break };
        *sought = Some(search.clone());
    }
}

fn mails(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let runtime = cx.runtime();
        let shown: Signal<Vec<Row>> = cx.state(Vec::new());
        let heights = VariableHeights::new(&runtime, 0, HEIGHT);
        cx.retain(runtime.effect(with!([app, shown, heights, runtime] move || {
            let mixed = app.several() && (app.only.get().is_none() || app.listed() == Place::Everywhere);
            let sought = app.sought.borrow().clone();
            let sections = app.sections.with(|all| all.iter().map(|(at, found)| (*at, found_name(*found))).collect::<Vec<_>>());
            let rows = app.items.with(|items| {
                let parts = if sections.is_empty() { by_day(items, &clock::days()) } else { sections };
                app.titles.replace(parts.iter().map(|(at, _)| *at).collect());
                let mut rows = rows(items, &parts, mixed);
                show_passages(&mut rows, &sought);
                // Followed too: an answer sent changes the count, not the line.
                app.threads.with(|threads| {
                    for row in &mut rows {
                        if let Row::Mail { mail, talk, .. } = row
                            && let Some(thread) = threads.get(&mail.id)
                        {
                            *talk = Some(Arc::new(Talk::new(mail, thread, app.address_of(&mail.id))));
                        }
                    }
                });
                rows
            });
            runtime.batch(|| {
                let tall = |row: &Row| if matches!(row, Row::Title(_)) { TITLE_HEIGHT } else { HEIGHT };
                heights.replace(rows.iter().map(tall)).expect("heights above zero");
                shown.set(rows);
            });
        })));
        variable_virtual_list(
            app.offset.clone(),
            heights,
            6,
            // A mail that changes is another line.
            move |at| shown.with(|rows| rows.get(at).cloned()),
            with!([app] move |_, row: Option<Row>, cx| match row {
                Some(Row::Mail { mail, mixed, sought, talk }) => line(&app, &mail, mixed, sought, talk.as_deref(), cx),
                Some(Row::Title(name)) => title_line(name),
                None => div(),
            }),
        )
        .on_mount(with!([app] move |node| *app.list.borrow_mut() = Some(node)))
        .scrollbar_style(edge_bar())
        .role(Semantic::ListBox)
        .accessible_label("Mails")
        .w_full()
        .flex_grow(1.)
        .flex_basis(0.)
    })
    .flex_grow(1.)
    .flex_basis(0.)
    .min_h(0.)
    .w_full()
}

/// Asks before many mails move at once.
pub fn crowd(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let shown = with!([app] move || app.crowd.get().is_some());
        let close = with!([app] move || { app.crowd.set(None); });
        // What it says stays as it fades.
        let told: Signal<(String, &'static str, &'static str)> = cx.state(Default::default());
        cx.retain(app.runtime.effect(with!([app, told] move || {
            let Some(moving) = app.crowd.get() else { return };
            let (act, about) = match moving.to {
                Role::Trash => ("Supprimer", "Ils vont dans la corbeille."),
                Role::Archive => ("Archiver", "Ils quittent la boîte de réception et restent dans les archives."),
                _ => ("Remettre en réception", "Ils reviennent dans la boîte de réception."),
            };
            told.set((format!("{act} {} mails ?", thousands(moving.mails.len())), about, act));
        })));
        let title = with!([told] move || told.with(|told| told.0.clone()));
        let about = with!([told] move || format!("{} Tu pourras annuler juste après.", told.with(|told| told.1)));
        let act = switch(
            with!([told] move || told.with(|told| told.2)),
            with!([app] move |act, _| primary(None, act).on_click(with!([app] move || app.move_crowd()))),
        );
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
                    .child(quiet(None, "Ne rien changer").on_click(close.clone()))
                    .child(act),
            );
        dialog("Beaucoup de mails", 420., cx, shown, close, content)
    })
}

fn title_line(name: &str) -> View {
    row()
        .w_full()
        .h(TITLE_HEIGHT)
        .pl(20.)
        .items_center()
        .border_edges(UNDER)
        .border_color(BETWEEN)
        .child(text(name.to_owned()).text_size(14.5).font_weight(600).text_color(READ))
}

/// Who a line is about: those written here are about whom they go to.
fn who(mail: &Summary) -> String {
    match mail.folder {
        Role::Drafts | Role::Sent if mail.to.trim().is_empty() => "Sans destinataire".into(),
        Role::Drafts | Role::Sent => format!("À : {}", mail.to),
        _ => mail.from.name.clone(),
    }
}

pub fn subject(subject: &str) -> &str {
    if subject.trim().is_empty() { "(sans objet)" } else { subject }
}

fn line(
    app: &App,
    mail: &Arc<Summary>,
    mixed: bool,
    sought: Option<Arc<Search>>,
    talk: Option<&Talk>,
    cx: &mut Context,
) -> View {
    let id = mail.id.clone();
    let who = talk.map_or_else(|| who(mail), |talk| talk.who.clone());
    let label = match talk {
        Some(talk) => format!("{who}, {} mails, {}", talk.count, subject(&mail.subject)),
        None => format!("{who}, {}", subject(&mail.subject)),
    };
    // Those chosen together, or the one open.
    let selected = with!([app, id] move || {
        let marked = app.marked.with(|marked| (!marked.is_empty()).then(|| marked.contains(&id)));
        marked.unwrap_or_else(|| app.selected.with(|now| now.as_ref() == Some(&id)))
    });
    let strong = if mail.seen { 400 } else { 600 };
    let found = app.runtime.untracked(|| app.listed()) == Place::Everywhere;
    let over = cx.state(false);
    let side = switch(
        with!([over] move || over.get()),
        with!([app, mail] move |over, _| if over { quick(&app, &mail) } else { dot(&mail) }),
    );
    let top = row()
        .w_full()
        .gap(6.)
        .items_center()
        .child(filling(
            row()
                .w_full()
                .gap(5.)
                .items_center()
                .child(
                    text(who)
                        .text_size(14.5)
                        .font_weight(strong)
                        .text_color(if mail.seen { READ } else { TEXT })
                        .truncate()
                        .min_w(0.),
                )
                // In sight, however long the names.
                .when_some(talk, |view, talk| {
                    view.child(text(format!("({})", talk.count)).text_size(13.5).text_color(DETAIL).shrink_0())
                }),
        ))
        .child(facts(mail).shrink_0());
    let middle = row()
        .w_full()
        .gap(6.)
        .items_center()
        .child(filling(
            text(subject(&mail.subject))
                .text_size(14.)
                .font_weight(if mail.seen { 400 } else { 500 })
                .text_color(if mail.seen { READ_SUBJECT } else { TEXT })
                .truncate(),
        ))
        .when(found, |view| view.child(text(role_name(mail.folder)).text_size(12.).text_color(DETAIL).shrink_0()));
    let words = match sought {
        // Nothing until it is read: the first words would show for an instant.
        Some(search) => {
            let part: Signal<Option<String>> = cx.state(None);
            app.seek_passage(&mail.id, &search, &part);
            let first = mail.preview.clone();
            text_signal(move || {
                part.with(|part| part.as_ref().map(|part| if part.is_empty() { &first } else { part }.clone()))
                    .unwrap_or_default()
            })
        }
        None => text(mail.preview.clone()),
    };
    let words = column().gap(3.).items_stretch().child(top).child(middle).child(
        row()
            .w_full()
            .h(18.)
            .gap(8.)
            .items_center()
            .child(filling(words.text_size(13.5).text_color(DETAIL).truncate()))
            .when_some(app.line(mail.id.account).filter(|_| mixed), |view, line| view.child(account_mark(line, 13.))),
    );
    let line = row()
        .w_full()
        .h(HEIGHT)
        .pr(20.)
        .items_center()
        .border_edges(UNDER)
        .border_color(BETWEEN)
        .cursor(Cursor::Pointer)
        .role(Semantic::ListBoxOption)
        .focusable(false)
        .accessible_label(label)
        // Chosen, it stays so under the pointer.
        .reactive_style(with!([selected, over] move || match (selected(), over.get()) {
            (true, _) => Styles::new().bg(RAISED),
            (false, true) => Styles::new().bg(CARD),
            (false, false) => Styles::new(),
        }))
        .selected_when(selected)
        .child(side.w(SIDE).h_full().shrink_0())
        .child(filling(words))
        .on_event(watch_pointer(over))
        .on_click_with(with!([app] move |modifiers| {
            app.leave_search();
            app.press(&id, modifiers);
        }));
    on_right_click(line, with!([app, mail] move || for_mail(&app, &mail)))
}

/// What a line says at its end.
fn facts(mail: &Summary) -> View {
    row()
        .gap(6.)
        .items_center()
        .when(mail.attached, |view| view.child(icon(Icon::Clip, 14., DETAIL)))
        .when(mail.starred, |view| view.child(icon_filled(Icon::Star, 12., TEXT)))
        .child(text(clock::short(mail.date)).text_size(13.).text_color(DETAIL))
}

/// Before a line: whether it is unread.
fn dot(mail: &Summary) -> View {
    let dot = div().size(DOT, DOT).shrink_0().rounded(DOT / 2.).when(!mail.seen, |view| view.bg(PRIMARY));
    column().size(SIDE, HEIGHT - UNDER.bottom).items_center().justify_center().child(dot)
}

/// What is done most, before the line under the pointer: a ring around the
/// dot, which stays where it is, and the trash under it.
fn quick(app: &App, mail: &Arc<Summary>) -> View {
    let button = |symbol: View, label: &str, act: fn(&App, &[Arc<Summary>])| {
        let view = plain(label).size(PRESS, PRESS).shrink_0().items_center().justify_center().child(symbol);
        on_hover(view, |part| Styles::new().text_color(mix(DETAIL, TEXT, part)))
            .on_click(with!([app, mail] move || act(&app, &app.with_it(&mail))))
            // On the left: over it, it would hide who the mail is from.
            .tooltip(Tooltip::from(label).placement(LEFT))
    };
    let seen = match mail.seen {
        true => button(icon_plain(Icon::Circle, 14.), "Marquer comme non lu", App::toggle_seen),
        false => {
            let ring = row().size(PRESS, PRESS).items_center().justify_center().child(icon_plain(Icon::Circle, 14.));
            let ring = div().absolute().left(0.).top(0.).pointer_events(false).child(ring);
            button(dot(mail).size(PRESS, PRESS).relative().child(ring), "Marquer comme lu", App::toggle_seen)
        }
    };
    let none = || div().size(PRESS, PRESS).shrink_0();
    // As much over the ring as under it.
    column()
        .size(SIDE, HEIGHT - UNDER.bottom)
        .items_center()
        .justify_center()
        .child(none())
        .child(if mail.folder == Role::Drafts { dot(mail).size(PRESS, PRESS) } else { seen })
        .child(if mail.folder == Role::Trash {
            none()
        } else {
            button(icon_plain(Icon::Trash, 14.), "Supprimer", App::delete)
        })
}

/// Its icon, its name, its key, and what it does to the mails chosen.
pub type Offer = (Icon, &'static str, &'static str, fn(&App, &[Arc<Summary>]));

/// What can be done with several mails at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offered {
    can_archive: bool,
    is_away: bool,
    can_delete: bool,
    /// Whether they are all read, unless they are only drafts.
    seen: Option<bool>,
    starred: bool,
}

impl Offered {
    pub fn of(app: &App, mails: &[Arc<Summary>]) -> Self {
        let mut read = mails.iter().filter(|mail| mail.folder != Role::Drafts).map(|mail| mail.seen).peekable();
        Self {
            can_archive: mails.iter().any(|mail| can_archive(app, mail)),
            is_away: !mails.iter().any(|mail| mail.folder == Role::Inbox) && mails.iter().any(|mail| put_away(mail)),
            can_delete: mails.iter().any(|mail| mail.folder != Role::Trash),
            seen: read.peek().is_some().then(|| read.all(|seen| seen)),
            starred: mails.iter().all(|mail| mail.starred),
        }
    }

    /// As the keys do them.
    pub fn offers(self) -> Vec<Offer> {
        let mut offers: Vec<Offer> = Vec::new();
        if self.can_archive {
            offers.push((Icon::Archive, "Archiver", "E", App::archive));
        } else if self.is_away {
            offers.push((Icon::Back, "Remettre en réception", "E", App::archive));
        }
        match self.seen {
            Some(true) => offers.push((Icon::Mail, "Marquer comme non lus", "U", App::toggle_seen)),
            Some(false) => offers.push((Icon::MailOpen, "Marquer comme lus", "U", App::toggle_seen)),
            None => {}
        }
        offers.push((Icon::Star, if self.starred { "Ne plus suivre" } else { "Suivre" }, "S", App::toggle_star));
        if self.can_delete {
            offers.push((Icon::Trash, "Supprimer", "Suppr", App::delete));
        }
        offers
    }
}

fn put_away(mail: &Summary) -> bool {
    matches!(mail.folder, Role::Archive | Role::Trash | Role::Spam)
}

fn can_archive(app: &App, mail: &Summary) -> bool {
    mail.folder == Role::Inbox && app.runtime.untracked(|| app.has(Role::Archive, Some(mail.id.account)))
}

/// What a right click offers for a mail, or for all those chosen with it.
/// Nothing here opens it.
pub fn for_mail(app: &App, mail: &Arc<Summary>) -> Vec<Item> {
    let mails = app.with_it(mail);
    if mails.len() > 1 {
        let offers = app.runtime.untracked(|| Offered::of(app, &mails)).offers();
        let offer =
            |(symbol, label, keys, act): Offer| entry(symbol, label, keys, with!([app] move || app.with_chosen(act)));
        let mut items: Vec<_> = offers.into_iter().map(offer).collect();
        items.push(Item::Rule);
        items.push(entry(Icon::X, "Tout désélectionner", "Échap", with!([app] move || app.unmark())));
        return items;
    }
    let all = |symbol: Icon, label: &str, keys: &'static str, act: fn(&App, &[Arc<Summary>])| {
        entry(symbol, label, keys, with!([app, mail] move || act(&app, std::slice::from_ref(&mail))))
    };
    let act = |symbol: Icon, label: &str, keys: &'static str, act: fn(&App, &Arc<Summary>)| {
        entry(symbol, label, keys, with!([app, mail] move || act(&app, &mail)))
    };
    let mut items = Vec::new();
    match mail.folder {
        Role::Drafts => items.push(act(Icon::Pencil, "Modifier", "M", App::edit_draft)),
        _ => {
            items.push(act(Icon::Reply, "Répondre", "R", App::reply));
            items.push(act(Icon::Forward, "Transférer", "F", App::forward));
        }
    }
    items.push(Item::Rule);
    items.push(match mail.starred {
        true => all(Icon::Star, "Ne plus suivre", "S", App::toggle_star),
        false => all(Icon::Star, "Suivre", "S", App::toggle_star),
    });
    if mail.folder != Role::Drafts {
        items.push(match mail.seen {
            true => all(Icon::Mail, "Marquer comme non lu", "U", App::toggle_seen),
            false => all(Icon::MailOpen, "Marquer comme lu", "U", App::toggle_seen),
        });
    }
    if put_away(mail) {
        items.push(all(Icon::Back, "Remettre en réception", "E", App::archive));
    } else if can_archive(app, mail) {
        items.push(all(Icon::Archive, "Archiver", "E", App::archive));
    }
    // About whom it is from; those written here are from oneself.
    if !matches!(mail.folder, Role::Drafts | Role::Sent) {
        let address = mail.from.address.clone();
        items.push(Item::Rule);
        items.push(entry(
            Icon::Person,
            "Voir tous ses mails",
            "",
            with!([app, address] move || app.search_for(&address)),
        ));
        items.push(entry(Icon::Copy, "Copier son adresse", "", with!([app] move || app.copy(&address))));
        if mail.folder == Role::Inbox {
            items.push(match app.runtime.untracked(|| app.listed()) == Place::Blocked {
                true => act(Icon::Unblock, "Débloquer l'expéditeur", "B", App::block),
                false => act(Icon::Block, "Bloquer l'expéditeur", "B", App::block),
            });
        }
    }
    if mail.folder != Role::Trash {
        items.push(Item::Rule);
        items.push(all(Icon::Trash, "Supprimer", "Suppr", App::delete));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Peek, trial::Trial};
    use mail_data::{MailId, Person, text::fold};

    fn mail(date: i64) -> Arc<Summary> {
        Arc::new(Summary {
            id: MailId { account: 1, local: date.to_string() },
            folder: Role::Inbox,
            from: Person { name: "Léa".into(), address: "lea@atelier.example".into() },
            to: String::new(),
            subject: String::new(),
            preview: String::new(),
            date,
            seen: true,
            starred: false,
            attached: false,
            thread: 0,
        })
    }

    #[test]
    fn each_day_is_over_its_mails_and_empty_ones_do_not_show() {
        let days = [(100, "a"), (50, "b"), (20, "c"), (i64::MIN, "d")];
        let mails = [130, 100, 99, 10].map(mail);
        let starts = by_day(&mails, &days);
        let rows = rows(&mails, &starts, false);
        let names: Vec<_> = rows
            .iter()
            .map(|row| match row {
                Row::Title(name) => (*name).to_owned(),
                Row::Mail { mail, .. } => mail.date.to_string(),
            })
            .collect();
        assert_eq!(names, ["a", "130", "100", "b", "99", "d", "10"]);
        assert_eq!(starts, [(0, "a"), (2, "b"), (3, "d")]);
    }

    #[test]
    fn a_mail_found_by_its_text_shows_where() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        let search = |typed: &str| {
            app.query.set(typed.into());
            app.relist();
            here.until("la réponse", || *app.sought.borrow() == Arc::new(Search::new(typed)));
            let list = column().h(800.).items_stretch().child(mails(app));
            here.laid_out(WIDTH, list).into_iter().map(|(text, _)| text).collect::<Vec<_>>()
        };
        // In the middle of the mail about the plans, whose first words are others.
        let texts = search("coulissante");
        let title = texts.iter().position(|text| text == "Contenu du mail").expect("found by its text");
        assert!(
            texts[title..].iter().any(|text| text.starts_with('…') && fold(text).contains("coulissante")),
            "{texts:?}"
        );
        // The same mail, found elsewhere in its text.
        let texts = search("radiateur");
        assert!(texts.iter().any(|text| text.starts_with('…') && fold(text).contains("radiateur")), "{texts:?}");
    }

    #[test]
    fn a_conversation_says_who_is_in_it_and_its_count() {
        let here = Trial::new();
        let app = &here.app;
        here.until("la liste", || app.loaded.get_untracked());
        // Narrow, for the names not to fit.
        let list = column().h(800.).items_stretch().child(mails(app));
        let texts = here.laid_out(230., list);
        let at = texts.iter().position(|(text, _)| text == "Paul Mercier").expect("Paul");
        let (count, place) = &texts[at + 1];
        assert_eq!(count, "(4)");
        assert!(place.width > 10. && place.x >= texts[at].1.x + texts[at].1.width, "{texts:?}");
        assert!(texts.iter().any(|(text, _)| text == "Nora Haddad, Samir Ouali"), "{texts:?}");
    }
}
