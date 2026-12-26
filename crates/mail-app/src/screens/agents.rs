//! What AI agents may do with the mails: for all the addresses at once, or for
//! each one.
use super::settings::{heading, setting, symbol};
use crate::{app::App, motion::unfold, ui::*, with};
use mail_store::{Right, Sending};
use std::rc::Rc;
use zgx::{compose::prelude::*, reactive::Signal, scene::Insets};

const ABOUT: &str = "Ce qu'un agent comme Claude Code peut faire avec tes mails, par l'accès « Mail.exe agents ». Un agent \
                     qui a accès au terminal de ton PC peut contourner ces réglages.";

const CLAUDE_CODE: &str = "Utiliser mes mails dans Claude Code";

/// On, off, or not the same for all of them.
type State = Option<bool>;

pub fn agents(app: &App, cx: &mut Context) -> View {
    let addresses: Vec<String> = app.lines.iter().map(|line| line.owner.address.clone()).collect();
    let one = addresses.len() == 1;
    let title = if one { "Droits des agents" } else { "Toutes les adresses" };
    let all = column()
        .items_stretch()
        .child(muted(ABOUT, 13.5).line_height(21.).mb(20.).text_wrap(true))
        .child(div().h(1.).bg(LINE))
        .child(claude_code(app))
        .child(heading(title).mt(32.))
        .child(div().h(1.).bg(LINE))
        .child(rights(app, &addresses.clone().into()));
    if one {
        return all;
    }
    // One address unfolded at a time.
    let open: Signal<Option<usize>> = cx.state(None);
    let each = addresses.into_iter().enumerate().map(|(at, address)| {
        let line = &app.lines[at];
        let symbol = line.service.map_or_else(|| mark(&line.mark, 21.), |service| service_mark(service, 21.));
        let is_open = with!([open] move || open.get() == Some(at));
        let only: Rc<[String]> = Rc::new([address.clone()]);
        let head = plain(address.clone())
            .h(52.)
            .gap(12.)
            .rounded(0.)
            .items_center()
            .border_edges(Insets { bottom: 1., ..Default::default() })
            .border_color(BORDER)
            .child(symbol)
            .child(filling(text(address).text_size(13.5).font_weight(500).truncate()))
            .child(folding(is_open.clone()))
            .on_click(with!([open] move || {
                open.update(|open| *open = if *open == Some(at) { None } else { Some(at) });
            }));
        let content = unfold(is_open, with!([app] move || rights(&app, &only).pl(33.).pb(10.)));
        column().items_stretch().child(head).child(content)
    });
    all.child(heading("Par adresse").mt(32.)).child(div().h(1.).bg(BORDER)).children(each.collect::<Vec<_>>())
}

fn of(right: Right) -> Icon {
    match right {
        Right::Read => Icon::Search,
        Right::Files => Icon::Clip,
        Right::Draft => Icon::Draft,
        Right::Sort => Icon::Archive,
        Right::Send => Icon::Send,
    }
}

fn claude_code(app: &App) -> View {
    let skill = &app.preferences.skill;
    let on = with!([skill] move || Some(skill.get()));
    let click = with!([app, skill] move || {
        let on = !skill.with_untracked(|on| *on);
        app.kept(app.preferences.teach_claude_code(on));
    });
    setting(
        claude_code_mark(20.),
        CLAUDE_CODE,
        "Ajoute un skill à Claude Code sur ce PC.",
        toggle(CLAUDE_CODE, on, || true, click),
    )
}

fn rights(app: &App, addresses: &Rc<[String]>) -> View {
    column().items_stretch().children(Right::ALL.map(|right| {
        if right == Right::Send {
            return setting(symbol(of(right)), right.name(), right.about(), sending(app, addresses));
        }
        let state = with!([app, addresses] move || -> State {
            app.preferences.rights_changed.get();
            let rights = app.preferences.rights.borrow();
            let mut all = addresses.iter().map(|address| rights.allows(address, right));
            let first = all.next()?;
            all.all(|one| one == first).then_some(first)
        });
        // Nothing to open nor to sort without reading.
        let able = with!([app, addresses] move || {
            app.preferences.rights_changed.get();
            let rights = app.preferences.rights.borrow();
            !matches!(right, Right::Files | Right::Sort)
                || addresses.iter().any(|address| rights.allows(address, Right::Read))
        });
        let click = with!([app, addresses, state] move || {
            let on = app.runtime.untracked(&state) != Some(true);
            app.kept(app.preferences.allow(&addresses, right, on));
        });
        setting(symbol(of(right)), right.name(), right.about(), toggle(right.name(), state, able, click))
    }))
}

/// How a mail of an agent leaves. None is marked when the addresses differ.
fn sending(app: &App, addresses: &Rc<[String]>) -> View {
    row().gap(2.).mr(-10.).children(Sending::ALL.map(|sending| {
        let chosen = with!([app, addresses] move || {
            app.preferences.rights_changed.get();
            let rights = app.preferences.rights.borrow();
            addresses.iter().all(|address| rights.sending(address) == sending)
        });
        plain(sending.name())
            .h(28.)
            .px(10.)
            .rounded(7.)
            .items_center()
            .hover(|s| s.bg(RAISED))
            .reactive_style(with!([chosen] move || match chosen() {
                true => Styles::new().bg(RAISED_MORE).text_color(TEXT),
                false => Styles::new().text_color(MUTED),
            }))
            .selected_when(chosen)
            .child(text(sending.name()).text_size(13.))
            .on_click(with!([app, addresses] move || app.kept(app.preferences.let_send(&addresses, sending))))
    }))
}
