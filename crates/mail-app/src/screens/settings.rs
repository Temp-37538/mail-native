//! The settings, in a large window: their parts on the left, what each holds on
//! the right.
use super::{
    agents,
    connect::{SERVICES, choice},
    help,
    sidebar::state_name,
};
use crate::{
    app::{App, Line, Link, OnlyHere, Settings},
    clock,
    menu::editing,
    motion::follow,
    native,
    pen::Pen,
    preferences::DELAYS,
    signing,
    ui::{self, *},
    with,
};
use mail_store::{Period, Signature};
use std::{rc::Rc, time::Duration};
use zgx::{compose::prelude::*, reactive::Signal, scene::Insets};

const WIDTH: f32 = 1200.;
const HEIGHT: f32 = 640.;
/// On each side in a small window, for the mails to show there too.
const BESIDE: f32 = 32.;
const BLUR: f32 = 9.;
const VEIL: Duration = Duration::from_millis(140);

const NOTICES: &str = "Notifications de Windows";

const ABOUT_LEAVING: &str = "Te déconnecter retire de ce PC l'accès, les mails, les brouillons, la signature et ce \
                             qui attend de partir de cette adresse. Les mails reçus et envoyés restent dans ta boîte, sur internet.";

const ABOUT_SIGNING: &str = "Elle s'ajoute à la fin de tes nouveaux mails, et au-dessus du mail cité dans tes réponses et \
                             transferts. Laisse vide pour n'en avoir aucune.";

const ABOUT_ERASING: [&str; 2] = [
    "Partent d'un coup : tes comptes et leurs accès, les mails gardés ici, tes réglages, ce que Claude Code a appris \
     de Mail et ce que Windows sait de l'appli.",
    "Rien ne change chez Gmail ou Outlook : tes mails reçus et envoyés y restent.",
];

/// What takes the place of a part of the settings, until it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Within {
    /// The person is asked before an account goes, or everything.
    Leave(u32),
    Erase,
    /// The signature of an account is written.
    Sign(u32),
}

/// The mails, blurred while the settings are over them.
pub fn behind(app: &App, mails: View) -> View {
    let app = app.clone();
    component(move |cx| {
        let part = follow(cx, 0., VEIL, with!([app] move || if app.settings.get().is_some() { 1. } else { 0. }));
        watch(cx, &app, &part);
        cx.retain(app.runtime.effect(with!([app, part] move || {
            app.blurred.set(part.get() > 0.);
        })));
        mails.reactive_style(move || match part.get() {
            0. => Styles::new(),
            part => Styles::new().filter_blur(BLUR * part),
        })
    })
}

/// For the trials on Windows: each frame while the settings open and close, how
/// far the blur is, and whether the page itself (`p`) or its image (`i`) shows.
fn watch(cx: &mut Context, app: &App, part: &Signal<f32>) {
    if std::env::var_os("MAIL_MESURE").is_none() {
        return;
    }
    let (tasks, frames) = (cx.tasks(), cx.frames());
    // The trials wait for this file, which the first page makes.
    let opened = std::cell::Cell::new(false);
    cx.retain(app.runtime.effect(with!([app, part] move || {
        let open = app.settings.with(Option::is_some);
        if !opened.replace(opened.get() || open) && !open {
            return;
        }
        let (app, part, frames) = (app.clone(), part.clone(), frames.clone());
        tasks.spawn(async move {
            let began = std::time::Instant::now();
            let mut line = format!("reglages {} :", if open { "ouverts" } else { "fermes" });
            while began.elapsed() < Duration::from_millis(1800) {
                frames.next().await;
                let what = if app.sheet.is_image() { 'i' } else { 'p' };
                line += &format!(" {}ms/{:.2}{what}", began.elapsed().as_millis(), part.with_untracked(|part| *part));
            }
            crate::sheet::measure(&(line + "\n"));
        });
    })));
}

pub fn dialog(app: &App) -> View {
    let app = app.clone();
    component(move |cx| {
        let within: Signal<Option<Within>> = cx.state(None);
        // The part last shown stays while the window goes.
        let part = cx.state(Settings::Accounts);
        cx.retain(app.runtime.effect(with!([app, part, within] move || {
            if let Some(now) = app.settings.get() {
                part.set(now);
                within.set(None);
            }
        })));
        let close = with!([app] move || {
            app.settings.set(None);
        });
        let entry = |now: Settings, symbol: Icon, label: &str| {
            let chosen = with!([part] move || part.get() == now);
            plain(label)
                .h(34.)
                .px(10.)
                .gap(10.)
                .shrink_0()
                .rounded(8.)
                .items_center()
                .justify_start()
                .hover(|s| s.bg(RAISED))
                .reactive_style(with!([chosen] move || match chosen() {
                    true => Styles::new().bg(RAISED).text_color(TEXT),
                    false => Styles::new().text_color(MUTED),
                }))
                .selected_when(chosen)
                .child(icon_plain(symbol, 16.))
                .child(text(label.to_owned()).text_size(13.5))
                .on_click(with!([app, within] move || {
                    within.set(None);
                    app.settings.set(Some(now));
                }))
        };
        let side = column()
            .w(212.)
            .h_full()
            .shrink_0()
            .px(12.)
            .pt(20.)
            .gap(2.)
            .items_stretch()
            .border_edges(Insets { right: 1., ..Default::default() })
            .border_color(BORDER)
            .child(text("Réglages").px(10.).mb(14.).text_size(17.).font_weight(600).letter_spacing(-0.3))
            .child(entry(Settings::Accounts, Icon::Mail, name(Settings::Accounts)))
            .child(entry(Settings::Agents, Icon::Agents, name(Settings::Agents)))
            .child(entry(Settings::General, Icon::Settings, name(Settings::General)))
            .child(entry(Settings::Keys, Icon::Keyboard, name(Settings::Keys)));
        let head = row()
            .w_full()
            .h(56.)
            .pl(32.)
            .pr(14.)
            .shrink_0()
            .items_center()
            .child(filling(
                text_signal(with!([part] move || name(part.get()).to_owned())).text_size(17.).font_weight(600),
            ))
            .child(icon_button(icon(Icon::X, 16., MUTED), "Fermer", "Fermer (Échap)", close.clone()));
        let content = switch(
            with!([part, within] move || (part.get(), within.get())),
            with!([app, within] move |(part, asked), cx| {
                let content = match (part, asked) {
                    (_, Some(Within::Erase)) => confirm_erasing(&app, &within),
                    (_, Some(Within::Leave(number))) => confirm(&app, number, &within),
                    (_, Some(Within::Sign(number))) => sign(&app, number, &within),
                    (Settings::Keys, None) => help::shortcuts(),
                    (Settings::General, None) => general(&app, &within),
                    (Settings::Agents, None) => agents::agents(&app, cx),
                    (Settings::Accounts, None) => accounts(&app, &within),
                };
                scroll(cx.state(0.))
                    .scrollbar_style(edge_bar())
                    .w_full()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_h(0.)
                    .child(column().w_full().px(32.).pt(4.).pb(28.).items_stretch().child(content))
            }),
        );
        let content = row().w_full().h_full().items_stretch().child(side).child(filling(
            column()
                .h_full()
                .items_stretch()
                .child(head)
                .child(content.flex_col().items_stretch().w_full().flex_grow(1.).flex_basis(0.).min_h(0.)),
        ));
        let shown = with!([app] move || app.settings.with(Option::is_some));
        // The dialog takes the width of its content.
        let window = cx.try_service::<WindowSize>();
        let content = content.h_full().reactive_style(move || {
            let most = window.as_ref().map_or(WIDTH, |size| size.0.get().0 - 2. * BESIDE);
            Styles::new().w(WIDTH.min(most))
        });
        ui::dialog("Réglages", WIDTH, cx, shown, close, content).w_auto().h(HEIGHT).max_h_percent(88.)
    })
}

fn name(part: Settings) -> &'static str {
    match part {
        Settings::Accounts => "Comptes",
        Settings::Agents => "IA",
        Settings::General => "Général",
        Settings::Keys => "Raccourcis clavier",
    }
}

/// Over a group of settings.
pub fn heading(words: &str) -> View {
    muted(words, 12.5).mb(8.)
}

/// The icon of a setting.
pub fn symbol(of: Icon) -> View {
    icon(of, 17., MUTED)
}

/// A setting: what it is, what it does, and what changes it.
pub fn setting(symbol: View, name: &str, about: &str, control: View) -> View {
    row()
        .w_full()
        .py(13.)
        .gap(24.)
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(LINE)
        // As wide for all, so that the words line up.
        .child(row().w(20.).mr(-10.).shrink_0().justify_center().child(symbol))
        .child(filling(
            column()
                .gap(3.)
                .items_stretch()
                .child(text(name.to_owned()).text_size(13.5).font_weight(500))
                .child(muted(about, 12.5).text_color(FAINT).line_height(18.).text_wrap(true)),
        ))
        .child(control.shrink_0())
}

/// One of a few values, side by side.
fn one_of(label: String, chosen: impl Fn() -> bool + Clone + 'static, click: impl Fn() + 'static) -> View {
    plain(label.clone())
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
        .child(text(label).text_size(13.))
        .on_click(click)
}

fn general(app: &App, within: &Signal<Option<Within>>) -> View {
    let preferences = &app.preferences;
    let default = match native::is_mail_client() {
        true => muted("C'est fait", 13.),
        false => quiet(None, "Choisir dans Windows")
            .mr(-14.)
            .on_click(with!([app] move || app.kept(app.preferences.become_mail_client()))),
    };
    let delay = |seconds: u32| {
        let label = if seconds == 0 { "Aucun".to_owned() } else { format!("{seconds} s") };
        one_of(
            label,
            with!([preferences] move || preferences.send_delay.get() == seconds),
            with!([app] move || app.kept(app.preferences.wait_before_sending(seconds))),
        )
    };
    let period = |period: Period| {
        one_of(
            period.name().to_owned(),
            with!([preferences] move || preferences.period.get() == period),
            with!([app] move || app.receive_since(period)),
        )
    };
    let periods = row().gap(2.).mr(-10.).children(Period::ALL.map(period));
    let delays = row().gap(2.).mr(-10.).children(DELAYS.map(delay));
    let images = toggle(
        "Toujours afficher les images d'internet",
        with!([preferences] move || Some(preferences.always_images.get())),
        || true,
        with!([app] move || {
            let on = app.preferences.always_images.with_untracked(|on| !on);
            app.kept(app.preferences.show_images(on));
        }),
    );
    let background = toggle(
        "Garder Mail en arrière-plan",
        with!([preferences] move || Some(preferences.background.get())),
        || true,
        with!([app] move || {
            let on = app.preferences.background.with_untracked(|on| !on);
            app.kept(app.preferences.stay_in_background(on));
        }),
    );
    let notices = toggle(
        NOTICES,
        with!([preferences] move || Some(preferences.notices.get())),
        || true,
        with!([app] move || {
            let on = app.preferences.notices.with_untracked(|on| !on);
            app.kept(app.preferences.tell_of_mails(on));
        }),
    );
    let quit = switch_or_none(
        with!([preferences] move || preferences.background.get()),
        with!([app] move |on, _| {
            on.then(|| {
                let quit = quiet(None, "Quitter").mr(-14.).on_click(with!([app] move || {
                    let quit = app.preferences.quit.borrow().clone();
                    if let Some(quit) = quit {
                        quit();
                    }
                }));
                setting(symbol(Icon::Power), "Quitter Mail", "Ferme l'appli pour de bon, jusqu'à ce que tu la rouvres.", quit)
            })
        }),
    );
    column()
        .items_stretch()
        .child(div().h(1.).bg(LINE))
        .child(setting(
            symbol(Icon::Mail),
            "Client mail par défaut",
            "Un clic sur une adresse, dans ton navigateur, ouvre un nouveau mail ici. Windows te demande de choisir Mail.",
            default,
        ))
        .child(setting(
            symbol(Icon::History),
            "Recevoir les mails depuis",
            "Les récents arrivent d'abord. Réduire retire les anciens de ce PC, jamais de ta boîte mail.",
            periods,
        ))
        .child(setting(symbol(Icon::Undo), "Annuler un envoi", "Le temps que tu as pour reprendre un mail après l'avoir envoyé.", delays))
        .child(setting(
            symbol(Icon::Image),
            "Toujours afficher les images d'internet",
            "L'expéditeur peut alors savoir que tu as ouvert son mail.",
            images,
        ))
        .child(setting(
            symbol(Icon::Bell),
            NOTICES,
            "Quand Mail n'est pas devant toi. Fenêtre fermée, il faut aussi le réglage suivant.",
            notices,
        ))
        .child(setting(
            symbol(Icon::Window),
            "Garder Mail en arrière-plan",
            "Mail démarre avec Windows sans montrer sa fenêtre. La fermer ne l'arrête plus.",
            background,
        ))
        .child(quit.flex_col().items_stretch())
        .child(setting(
            symbol(Icon::Trash),
            "Tout effacer de ce PC",
            "Retire tous tes comptes et tout ce que Mail a gardé ici. À faire avant de supprimer l'appli.",
            quiet(None, "Tout effacer").mr(-14.).on_click(with!([within] move || {
                within.set(Some(Within::Erase));
            })),
        ))
}

fn accounts(app: &App, within: &Signal<Option<Within>>) -> View {
    let add =
        SERVICES.map(|(label, service)| choice(label, service).on_click(with!([app] move || app.add_account(service))));
    column()
        .items_stretch()
        .child(heading("Tes comptes"))
        .child(div().h(1.).bg(BORDER))
        .children(app.lines.iter().map(|line| account(app, line, within)).collect::<Vec<_>>())
        .child(heading("Ajouter un compte").mt(32.))
        .children(add)
        .child(div().h(1.).bg(BORDER))
}

fn account(app: &App, line: &Rc<Line>, within: &Signal<Option<Within>>) -> View {
    let number = line.number;
    let state = with!([line] move || {
        let state = state_name(&line.link.get(), line.waiting.get());
        match line.since.get() {
            Some(since) => format!("{state}, mails reçus depuis {}, les plus anciens arrivent", clock::month(since)),
            None => state,
        }
    });
    // Only when the mailbox refuses: Google takes a password back when the
    // one of the account changes, for one.
    let again = switch_or_none(
        with!([line] move || matches!(line.link.get(), Link::Failed(_))),
        with!([app] move |refused, _| {
            refused.then(|| primary(None, "Se reconnecter").on_click(with!([app] move || app.sign_in(number))))
        }),
    );
    let leave = quiet(None, "Se déconnecter").on_click(with!([within] move || {
        within.set(Some(Within::Leave(number)));
    }));
    let signature = quiet(None, "Signature").on_click(with!([within] move || {
        within.set(Some(Within::Sign(number)));
    }));
    let symbol = line.service.map_or_else(|| mark(&line.mark, 21.), |service| service_mark(service, 21.));
    let words = column()
        .gap(2.)
        .items_stretch()
        .child(text(line.owner.address.clone()).text_size(13.5).font_weight(500).truncate())
        .child(text_signal(state).text_size(12.).text_color(FAINT));
    row()
        .w_full()
        .h(64.)
        .gap(12.)
        .items_center()
        .border_edges(Insets { bottom: 1., ..Default::default() })
        .border_color(BORDER)
        .child(symbol)
        .child(filling(words))
        .child(again.shrink_0())
        .child(row().shrink_0().child(signature).child(leave))
}

/// Where the signature of an account is written.
fn sign(app: &App, number: u32, within: &Signal<Option<Within>>) -> View {
    let (app, within) = (app.clone(), within.clone());
    component(move |cx| {
        let address = app.line(number).map(|line| line.owner.address.clone()).unwrap_or_default();
        let Signature { text: words, bold } = app.preferences.signature(&address);
        let end = words.len();
        let (words, bold) = (cx.state(words), cx.state(bold));
        let pen = Pen::new(&words, &bold, cx);
        let done = with!([within] move || {
            within.set(None);
        });
        let keep = with!([app, address, words, bold, done] move || {
            let signature = words.with_untracked(|words| bold.with_untracked(|bold| signing::trimmed(words, bold)));
            app.kept(app.preferences.sign(&address, signature));
            done();
        });
        let area = pen
            .area("Signature")
            .apply(bare_field)
            .scrollbar_style(edge_bar())
            .w_full()
            .h(190.)
            .text_size(14.)
            .line_height(23.)
            .text_wrap(true);
        let area = column()
            .w_full()
            .items_stretch()
            .p(14.)
            .rounded(8.)
            .border_1()
            .border_color(EDGE)
            .child(editing(focused(area, end, cx)));
        column()
            .gap(16.)
            .items_stretch()
            .child(text(format!("Signature de {address}")).font_weight(500).text_wrap(true))
            .child(muted(ABOUT_SIGNING, 13.).line_height(20.).text_wrap(true))
            .child(area)
            .child(
                row()
                    .gap(8.)
                    .items_center()
                    .child(primary(None, "Enregistrer").on_click(keep))
                    .child(quiet(None, "Annuler").on_click(done))
                    .child(div().flex_grow(1.))
                    .child(pen.buttons()),
            )
    })
}

fn confirm(app: &App, number: u32, within: &Signal<Option<Within>>) -> View {
    let address = app.lines.iter().find(|line| line.number == number).map(|line| line.owner.address.clone());
    let leave = with!([app] move || app.leave(number));
    sure(
        format!("Déconnecter {} ?", address.unwrap_or_default()),
        muted(ABOUT_LEAVING, 13.).line_height(20.).text_wrap(true),
        primary(None, "Se déconnecter").on_click(leave),
        within,
    )
}

fn confirm_erasing(app: &App, within: &Signal<Option<Within>>) -> View {
    let lost = lost(app.only_here());
    let about = column()
        .gap(14.)
        .items_stretch()
        .when_some(lost, |view, lost| {
            view.child(
                row()
                    .gap(10.)
                    .child(icon(Icon::Alert, 16., TEXT).mt(2.))
                    .child(filling(text(lost).text_size(13.5).font_weight(500).line_height(20.).text_wrap(true))),
            )
        })
        .children(ABOUT_ERASING.map(|words| muted(words, 13.).line_height(20.).text_wrap(true)));
    let erase = with!([app] move || app.erase());
    sure("Tout effacer de ce PC ?".into(), about, primary(None, "Tout effacer").on_click(erase), within)
}

/// What exists nowhere else, in the words of the person.
fn lost(only: OnlyHere) -> Option<String> {
    let counted = |count: usize, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{} {many}", thousands(count))),
    };
    let lost = [
        only.writing.then(|| "le mail que tu écris".to_owned()),
        counted(only.unsent, "mail pas encore parti", "mails pas encore partis"),
        counted(only.drafts, "brouillon", "brouillons"),
    ];
    let lost: Vec<String> = lost.into_iter().flatten().collect();
    let (last, others) = lost.split_last()?;
    let list = if others.is_empty() { last.clone() } else { format!("{} et {last}", others.join(", ")) };
    Some(format!("Perdu pour de bon : {list}."))
}

/// Asks before something is taken off this computer.
fn sure(question: String, about: View, go: View, within: &Signal<Option<Within>>) -> View {
    let stay = with!([within] move || {
        within.set(None);
    });
    column()
        .gap(16.)
        .items_stretch()
        .child(text(question).font_weight(500).text_wrap(true))
        .child(about)
        .child(row().mt(4.).gap(8.).child(go).child(quiet(None, "Annuler").on_click(stay)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_would_be_lost_is_named() {
        let said = |drafts, unsent, writing| lost(OnlyHere { drafts, unsent, writing }).unwrap_or_default();
        assert_eq!(said(0, 0, false), "");
        assert_eq!(said(1, 0, false), "Perdu pour de bon : 1 brouillon.");
        assert_eq!(
            said(3, 1, true),
            "Perdu pour de bon : le mail que tu écris, 1 mail pas encore parti et 3 brouillons."
        );
    }
}
