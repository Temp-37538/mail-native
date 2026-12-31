//! The folders, for all the accounts or for one, and the way to write.
use super::shell::title_strip;
use crate::{
    app::{App, Line, Link, Settings},
    clock,
    layout::MORE,
    motion::{QUICK, follow, turning, unfold},
    ui::*,
    with,
};
use mail_data::{
    Place, Role, Service,
    text::{fold, is_of_outlook},
};
use std::{f32::consts::FRAC_PI_2, rc::Rc};
use zgx::{
    compose::prelude::*,
    input::{EventContext, InputEvent, PointerButton},
    scene::Insets,
};

/// Wide enough for an address under its folder.
const WIDTH: f32 = 252.;
/// The room of the scrollbar, beside the folders.
const BAR: f32 = 8.;
/// The room of the arrow that unfolds a folder.
const ARROW: f32 = 18.;

const FIRST: [Place; 2] = [Place::Folder(Role::Inbox), Place::Folder(Role::Trash)];
const FOLDERS: [Place; 3] = [Place::Folder(Role::Sent), Place::Folder(Role::Drafts), Place::Blocked];

pub fn place_name(place: Place) -> &'static str {
    match place {
        Place::Folder(role) => role_name(role),
        Place::Blocked => "Bloqué",
        Place::Starred => "Suivis",
        Place::Everywhere => "Résultats",
    }
}

pub fn role_name(role: Role) -> &'static str {
    match role {
        Role::Inbox => "Boîte de réception",
        Role::Drafts => "Brouillons",
        Role::Sent => "Envoyés",
        Role::Archive => "Archives",
        Role::Spam => "Spam",
        Role::Trash => "Corbeille",
        Role::Own(name) => name.rsplit('/').next().unwrap_or(name),
    }
}

pub fn place_icon(place: Place) -> Icon {
    match place {
        Place::Folder(Role::Inbox) => Icon::Inbox,
        Place::Folder(Role::Drafts) => Icon::Draft,
        Place::Folder(Role::Sent) => Icon::Send,
        Place::Folder(Role::Archive) => Icon::Archive,
        Place::Folder(Role::Spam) => Icon::Spam,
        Place::Folder(Role::Trash) => Icon::Trash,
        Place::Folder(Role::Own(_)) => Icon::Folder,
        Place::Blocked => Icon::Block,
        Place::Starred => Icon::Star,
        Place::Everywhere => Icon::Search,
    }
}

pub fn sidebar(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        // The one white part of the sidebar: it is what is looked for here.
        let write = tinted(plain("Nouveau mail").text_color(ON_PRIMARY), PRIMARY, PRIMARY_HOVER)
            .h(36.)
            .px(11.)
            .gap(10.)
            .shrink_0()
            .rounded(8.)
            .items_center()
            .child(icon_plain(Icon::Write, 15.))
            .child(filling(text("Nouveau mail").text_size(13.).font_weight(600)))
            .child(text("C").text_size(12.).text_color(fade(ON_PRIMARY, 0.55)))
            .on_click(with!([app] move || app.write()));
        let places = column()
            .w_full()
            .gap(2.)
            .pr(BAR)
            .pb(12.)
            .items_stretch()
            .children(FIRST.map(|place| existing(&app, place)))
            .child(heading("Dossiers"))
            .children(FOLDERS.map(|place| existing(&app, place)))
            .child(more(&app))
            .children(app.lines.iter().map(|line| own_folders(&app, line)).collect::<Vec<_>>())
            .child(recents(&app));
        let places = scroll(cx.state(0.))
            .scrollbar_style(edge_bar())
            .w_full()
            .flex_grow(1.)
            .flex_basis(0.)
            .min_h(0.)
            .child(places);
        let settings = row_button("Réglages", Some(Icon::Settings))
            .on_event(with!([app] move |event: &mut EventContext| {
                if matches!(event.event, InputEvent::PointerDown { button: PointerButton::Primary, .. }) {
                    app.sheet.prepare();
                }
            }))
            .on_click(with!([app] move || app.open_settings(Settings::Accounts)));
        column()
            .w(WIDTH)
            .h_full()
            .shrink_0()
            .pl(10.)
            .pr(10. - BAR)
            .pb(12.)
            .gap(2.)
            .items_stretch()
            .bg(BACKGROUND)
            .border_edges(Insets { right: 1., ..Default::default() })
            .border_color(BORDER)
            .child(title_strip())
            .child(column().w_full().mt(2.).mb(12.).pr(BAR).items_stretch().shrink_0().child(write))
            .child(places)
            .child(column().pr(BAR).gap(2.).items_stretch().child(state(&app)).child(settings))
    })
}

/// What an account is doing, in a few words.
pub fn state_name(link: &Link, waiting: usize) -> String {
    match (waiting, link) {
        (_, Link::Failed(_)) => "Réception arrêtée".to_owned(),
        (0, Link::Offline) => "Hors ligne".to_owned(),
        (count, Link::Offline) => format!("Hors ligne, {count} en attente"),
        (0, Link::Starting) => "Réception…".to_owned(),
        (0, Link::UpToDate(at)) => format!("À jour à {}", clock::time(*at)),
        _ => "Envoi…".to_owned(),
    }
}

/// Whether what is shown is what the servers have: the account that is worst
/// off says it.
fn state(app: &App) -> View {
    let rank = |link: &Link| match link {
        Link::Failed(_) => (0, 0),
        Link::Offline => (1, 0),
        Link::Starting => (2, 0),
        Link::UpToDate(at) => (3, *at),
    };
    let words = with!([app] move || {
        let waiting = app.lines.iter().map(|line| line.waiting.get()).sum();
        let worst = app.lines.iter().map(|line| line.link.get()).min_by_key(rank);
        worst.map(|link| state_name(&link, waiting)).unwrap_or_default()
    });
    row()
        .w_full()
        .h(24.)
        .pl(10.)
        .shrink_0()
        .items_center()
        .child(filling(text_signal(words).text_size(12.).text_color(FAINT)))
        .child(icon_button(
            turning(
                icon(Icon::Refresh, 13., MUTED),
                with!([app] move || app.lines.iter().any(|line| line.exchanging.get())),
            ),
            "Recevoir",
            "Recevoir les nouveaux mails (F5)",
            with!([app] move || app.exchange(true)),
        ))
}

fn heading(words: &str) -> View {
    text(words.to_owned()).pl(10.).pt(14.).pb(6.).text_size(12.).text_color(FAINT)
}

/// What a switch shows, as wide as the sidebar.
fn wide(view: View) -> View {
    view.flex_col().items_stretch().w_full().shrink_0()
}

/// A line of the sidebar that can be pressed.
fn row_button(label: &str, symbol: Option<Icon>) -> View {
    plain(label)
        .w_full()
        .h(32.)
        .px(10.)
        .gap(10.)
        .shrink_0()
        .rounded(8.)
        .items_center()
        .justify_start()
        .text_color(MUTED)
        .hover(|s| s.bg(RAISED))
        .when_some(symbol, |view, symbol| view.child(icon_plain(symbol, 16.)))
        .child(filling(text(label.to_owned()).text_size(13.).truncate()))
}

/// The other places, once asked for. Opened, they stay among the recent ones.
fn more(app: &App) -> View {
    let head = row_button("Plus", Some(Icon::More)).on_click(on_or_off(&app.layout.more));
    let head = match app.several() {
        true => head.w_auto().ml(ARROW),
        false => head,
    };
    let places = unfold(
        with!([app] move || app.layout.more.get()),
        with!([app] move || {
                let one = |place: Place| {
                    let link = with!([app] move |shown: bool, _: &mut Context| {
                        let open = with!([app] move || app.go(place, None));
                        shown.then(|| row_button(place_name(place), Some(place_icon(place))).on_click(open))
                    });
                    let shown = with!([app] move || is_there(&app, place, None));
                    wide(switch_or_none(shown, link))
                };
                column().pl(if app.several() { ARROW + 16. } else { 16. }).items_stretch().children(MORE.map(one))
        }),
    );
    column().w_full().shrink_0().items_stretch().child(head).child(places)
}

/// A folder of the person in its tree: its name there, how deep it is, and
/// the whole name.
type Branch = (String, usize, &'static str);

/// Puts folders under those they are in. One in a folder that is not listed
/// keeps its name.
fn tree(mut names: Vec<&'static str>) -> Vec<Branch> {
    names.sort_by_cached_key(|name| name.split('/').map(fold).collect::<Vec<_>>());
    let branch = |name: &&'static str| {
        let above = |inner: &str| name.strip_prefix(inner).is_some_and(|rest| rest.starts_with('/'));
        let above: Vec<_> = names.iter().filter(|other| above(other)).collect();
        let start = above.iter().map(|other| other.len() + 1).max().unwrap_or(0);
        (name[start..].to_owned(), above.len(), *name)
    };
    names.iter().map(branch).collect()
}

/// The folders that an account has of its own, under its address.
fn own_folders(app: &App, line: &Rc<Line>) -> View {
    let number = line.number;
    let folders = with!([app] move || tree(app.own_folders(number)));
    let view = with!([app, line] move |folders: Vec<Branch>, _: &mut Context| {
        if folders.is_empty() {
            return None;
        }
        let unfolded = with!([app] move || app.layout.folded.with(|all| !all.contains(&number)));
        let press = with!([app] move || app.layout.fold_or_unfold_own(number));
        let spoken = format!("les dossiers de {}", line.owner.address);
        let head = plain(format!("Déplier ou replier {spoken}"))
            .w_full()
            .h(32.)
            .px(10.)
            .gap(10.)
            .rounded(8.)
            .items_center()
            .justify_start()
            .text_color(MUTED)
            .hover(|s| s.bg(RAISED))
            .child(symbol_of(&line))
            .child(filling(text(line.owner.address.clone()).text_size(12.5).truncate()))
            .on_click(press.clone());
        let head = row().w_full().items_center().child(arrow(&spoken, unfolded.clone(), press)).child(filling(head));
        // Another account can have a folder of its own called « Notes ».
        let outlook = line.service == Some(Service::Microsoft);
        let (others, folders): (Vec<_>, Vec<_>) =
            folders.into_iter().partition(|(_, _, name)| outlook && is_of_outlook(name));
        let folders = with!([app] move || {
            let branches = folders.iter().map(|one| branch(&app, number, one)).collect::<Vec<_>>();
            let others = (!others.is_empty()).then(|| other_folders(&app, number, others.clone()));
            let all = column().w_full().pl(ARROW).pt(2.).gap(2.).items_stretch().children(branches);
            all.when_some(others, |view, others| view.child(others))
        });
        Some(column().w_full().pt(8.).items_stretch().child(head).child(unfold(unfolded, folders)))
    });
    wide(switch_or_none(folders, view))
}

fn branch(app: &App, number: u32, (label, depth, name): &Branch) -> View {
    let place = Place::Folder(Role::own(name));
    let icon = icon_plain(Icon::Folder, 15.);
    // Beyond a few levels, the name needs the room.
    let indent = 14. * (*depth).min(4) as f32;
    link_as(app, place, Some(number), format!("{name}, dossier"), label.clone(), icon, 13.).pl(10. + indent)
}

/// The folders that Outlook keeps for itself, out of the way of the others.
fn other_folders(app: &App, number: u32, folders: Vec<Branch>) -> View {
    let head = row_button("Autres", Some(Icon::More))
        .expanded_when(with!([app] move || app.layout.others.with(|all| all.contains(&number))))
        .on_click(with!([app] move || app.layout.fold_or_unfold_others(number)));
    let places = unfold(
        with!([app] move || app.layout.others.with(|all| all.contains(&number))),
        with!([app] move || {
            // Its folder is often empty, so not listed: « Conflits » says more
            // than the start of « Problèmes de synchronisation/Conflits ».
            let one = |(label, depth, name): &Branch| {
                let label = label.rsplit('/').next().unwrap_or(label).to_owned();
                branch(&app, number, &(label, depth + 1, name))
            };
            let folders = folders.iter().map(one).collect::<Vec<_>>();
            column().w_full().pt(2.).gap(2.).items_stretch().children(folders)
        }),
    );
    column().w_full().shrink_0().items_stretch().child(head).child(places)
}

/// The places of « Plus » opened lately.
fn recents(app: &App) -> View {
    let view = with!([app] move |places: Vec<Place>, _: &mut Context| {
        if places.is_empty() {
            return div();
        }
        let clear = plain("Effacer les dossiers récents")
            .px(6.)
            .child(text("Effacer").text_size(12.).text_color(FAINT))
            .on_click(with!([app] move || app.layout.clear_recents()));
        let head = row().w_full().items_center().child(filling(heading("Récents"))).child(clear.pt(8.));
        column()
            .w_full()
            .gap(2.)
            .items_stretch()
            .child(head)
            .children(places.into_iter().map(|place| existing(&app, place)).collect::<Vec<_>>())
    });
    switch(with!([app] move || app.layout.recents.get()), view).flex_col().items_stretch().w_full().shrink_0()
}

/// Whether an account, or this one, has the place. All have most of them.
fn is_there(app: &App, place: Place, account: Option<u32>) -> bool {
    match place {
        Place::Folder(role @ (Role::Archive | Role::Spam)) => app.has(role, account),
        _ => true,
    }
}

/// A place, and its accounts when it is unfolded.
fn existing(app: &App, place: Place) -> View {
    let shown = with!([app] move || is_there(&app, place, None));
    let view = with!([app] move |shown: bool, _: &mut Context| shown.then(|| whole(&app, place)));
    wide(switch_or_none(shown, view))
}

/// What unfolds something and folds it back.
fn arrow(what: &str, unfolded: impl Fn() -> bool + Clone + 'static, press: impl Fn() + 'static) -> View {
    let spoken = format!("Déplier ou replier {what}");
    component(move |cx| {
        // Down when unfolded, to the right otherwise.
        let down = with!([unfolded] move || if unfolded() { 0. } else { 1. });
        let from = cx.runtime().untracked(&down);
        let turn = follow(cx, from, QUICK, down);
        plain(spoken)
            .size(ARROW, 32.)
            .items_center()
            .justify_center()
            .expanded_when(unfolded)
            .child(icon(Icon::Down, 14., FAINT).reactive_style(move || Styles::new().rotate(-FRAC_PI_2 * turn.get())))
            .on_click(press)
    })
    .shrink_0()
}

fn whole(app: &App, place: Place) -> View {
    let all = link(app, place, None);
    if !app.several() {
        return all;
    }
    let unfolded = with!([app] move || app.layout.unfolded.with(|places| places.contains(&place)));
    let arrow = arrow(place_name(place), unfolded.clone(), with!([app] move || app.layout.fold_or_unfold(place)));
    let accounts = unfold(
        unfolded,
        with!([app] move || {
                let one = |line: &Rc<Line>| {
                    let number = line.number;
                    let shown = with!([app] move || is_there(&app, place, Some(number)));
                    let view = with!([app, line] move |shown: bool, _: &mut Context| {
                        shown.then(|| link(&app, place, Some(&line)))
                    });
                    wide(switch_or_none(shown, view))
                };
                column().w_full().pl(ARROW).pt(2.).gap(2.).items_stretch().children(app.lines.iter().map(one).collect::<Vec<_>>())
        }),
    );
    column()
        .w_full()
        .items_stretch()
        .child(row().w_full().items_center().child(arrow).child(filling(all)))
        .child(accounts)
}

/// Whose mail it is: its service, and a letter where two accounts share it.
pub fn account_mark(line: &Line, size: f32) -> View {
    let service = line.service.map(|service| service_mark(service, size));
    row()
        .gap(5.)
        .shrink_0()
        .items_center()
        .when_some(service, |view, service| view.child(service))
        .when(!line.alone, |view| view.child(mark(&line.mark, size + 3.)))
}

/// Beside its address, the service of an account is enough.
pub fn symbol_of(line: &Line) -> View {
    line.service.map_or_else(|| mark(&line.mark, 16.), |service| service_mark(service, 14.).mx(1.))
}

/// Opens a place, for all the accounts or for one.
fn link(app: &App, place: Place, line: Option<&Rc<Line>>) -> View {
    let only = line.map(|line| line.number);
    let (label, symbol, size) = match line {
        Some(line) => (line.owner.address.clone(), symbol_of(line), 12.5),
        None => (place_name(place).to_owned(), icon_plain(place_icon(place), 16.), 13.),
    };
    let spoken = if line.is_some() { format!("{}, {label}", place_name(place)) } else { label.clone() };
    link_as(app, place, only, spoken, label, symbol, size)
}

fn link_as(app: &App, place: Place, only: Option<u32>, spoken: String, label: String, symbol: View, size: f32) -> View {
    let current = with!([app] move || app.listed() == place && app.only.get() == only);
    // The mails to read, or those to finish.
    let count = with!([app] move || {
        let Place::Folder(role) = place else { return 0 };
        app.folders.with(|all| {
            let asked = all.iter().filter(|(number, _)| only.is_none_or(|only| only == *number));
            let folders = asked.flat_map(|(_, folders)| folders).filter(|folder| folder.role == role);
            folders
                .map(|folder| match role {
                    Role::Inbox | Role::Own(_) => folder.unread,
                    Role::Drafts => folder.total,
                    _ => 0,
                })
                .sum::<usize>()
        })
    });
    let count = switch_or_none(count, |count, _| {
        (count > 0).then(|| text(thousands(count)).text_size(12.).font_weight(500).text_color(MUTED))
    });
    plain(spoken)
        .w_full()
        .h(32.)
        .px(10.)
        .gap(10.)
        .rounded(8.)
        .items_center()
        .justify_start()
        .hover(|s| s.bg(RAISED))
        .reactive_style(with!([current] move || match current() {
            true => Styles::new().bg(RAISED).text_color(TEXT).font_weight(500),
            false => Styles::new().text_color(MUTED),
        }))
        .selected_when(current)
        .child(symbol)
        .child(filling(text(label).text_size(size).truncate()))
        .child(count)
        .on_click(with!([app] move || app.go(place, only)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_under_those_they_are_in() {
        let tree = tree(vec!["Projets/2026", "Maison/Reçus", "Maison bis", "école", "Maison", "Maison/Reçus/Eau"]);
        let shown: Vec<_> = tree.iter().map(|(label, depth, _)| (label.as_str(), *depth)).collect();
        assert_eq!(
            shown,
            [("école", 0), ("Maison", 0), ("Reçus", 1), ("Eau", 2), ("Maison bis", 0), ("Projets/2026", 0)]
        );
    }
}
