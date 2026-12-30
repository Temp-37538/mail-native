//! L'interface : une fenêtre zgx sur des boîtes mail, celles de `mail_store`. Avec
//! `MAIL_DEMO`, les boîtes fictives de `mail_data::demo`, sans aucun compte.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod arrivals;
mod carried;
mod clock;
mod conversation;
mod erase;
mod files;
mod layout;
mod mailto;
mod menu;
mod motion;
mod native;
mod notices;
mod pen;
mod preferences;
mod reply;
mod screens;
mod session;
mod sheet;
mod signing;
mod tasks;
mod toaster;
#[cfg(test)]
mod trial;
mod ui;

use app::{App, Exits};
use layout::Layout;
use mail_data::{
    Accounts, Mailbox,
    demo::{ACCOUNTS, Demo},
};
use mail_store::{Homes, commands};
use native::{Asked, Tray};
use notices::{Desk, Notices};
use preferences::{Preferences, Saved};
use session::{Session, Stage};
use std::{
    cell::RefCell,
    io::{Read, Write},
    path::PathBuf,
    process::ExitCode,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use tasks::Tasks;
use zgx::{
    compose::prelude::*,
    reactive::Runtime,
    theme::{self, ThemeKind, Themes},
};
use zgx_desktop::{Application, ApplicationEvent, FontData, Titlebar, WindowFactory, WindowHandle, WindowOptions};

/// By which Windows knows the app.
const ID: &str = "fr.temp37538.mail-native";
const THEME: &str = "mail-sombre";

fn main() -> ExitCode {
    // Called by Neverest and Ortie, which need what opens the mailbox.
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let [vault, verb, name] = &arguments[..]
        && vault == "coffre"
    {
        return match serve_vault(verb, name) {
            Some(()) => ExitCode::SUCCESS,
            None => ExitCode::FAILURE,
        };
    }
    // Started by the window once it has erased everything, to end the work.
    if arguments == [erase::LAST] {
        if let Some(data) = data_folder() {
            erase::finish(&data);
        }
        return ExitCode::SUCCESS;
    }
    // Started by the program of an AI agent, which talks to it: no window.
    if let Some(("agents", words)) = arguments.split_first().map(|(first, rest)| (&**first, rest)) {
        let homes = || -> Result<Homes, String> {
            let data = data_folder().ok_or("The folder of the app was not found.")?;
            Ok(Homes { tools: carried::tools_beside(&data)?, data })
        };
        let output = std::io::stdout().lock();
        let done = match words {
            [mcp] if mcp == "mcp" => mail_store::agents::serve(homes, std::io::stdin().lock(), output)
                .map(|()| true)
                .map_err(|e| e.to_string()),
            words => homes().and_then(|homes| commands::run(&homes, words, output).map_err(|e| e.to_string())),
        };
        if let Err(error) = &done {
            eprintln!("{error}");
        }
        return if done == Ok(true) { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    // No console on Windows: an error at start is written to a file.
    if let Err(error) = run() {
        eprintln!("{error}");
        if let Some(folder) = data_folder() {
            let _ = std::fs::create_dir_all(&folder);
            let _ = std::fs::write(folder.join("erreur.txt"), error.to_string());
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Gives a secret of the vault to the program that asked, or keeps its own.
fn serve_vault(verb: &str, name: &str) -> Option<()> {
    match verb {
        "lire" => {
            let secret = mail_store::vault::read(name).ok()??;
            let mut output = std::io::stdout();
            output.write_all(&secret).and_then(|()| output.flush()).ok()
        }
        "ecrire" => {
            let mut secret = Vec::new();
            std::io::stdin().read_to_end(&mut secret).ok().filter(|size| *size > 0)?;
            mail_store::vault::keep(name, &secret).ok()
        }
        _ => None,
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut application = Application::new().application_id(ID)?;
    for (_, font) in sheet::FONTS {
        application = application.font(FontData::new(Arc::<[u8]>::from(font))?);
    }
    // The mails shown, and the window they are in, for what Windows asks.
    let front: Rc<RefCell<Option<Front>>> = Rc::default();
    // A link may start the app: it waits for the window.
    let links: Rc<RefCell<Vec<String>>> = Rc::default();
    let follow = with!([front, links] move || {
        let front = front.borrow();
        let Some((_, mails)) = &*front else { return };
        let links = links.take();
        if let (Some(app), Some(draft)) = (mails(), links.iter().find_map(|link| mailto::draft(link))) {
            app.settings.set(None);
            app.write_with(draft);
        }
    });
    let asked = with!([front, links, follow] move |event: ApplicationEvent, _: &WindowFactory| {
        if let ApplicationEvent::OpenUrls(urls) = event {
            links.borrow_mut().extend(urls);
        }
        if let Some((window, _)) = &*front.borrow() {
            window.set_visible(true);
            window.request_focus();
        }
        follow();
    });
    let demo = std::env::var_os("MAIL_DEMO").is_some();
    let data = data_folder().filter(|_| !demo);
    // Only as Windows starts: opened by hand, it shows.
    let hidden = std::env::args().any(|word| word == native::HIDDEN) && Saved::of(data.as_ref()).background;
    application
        .on_application_event(asked)
        .window(WindowOptions {
            title: "Mail".into(),
            visible: !hidden,
            width: 1280.,
            height: 820.,
            min_size: Some((940., 600.)),
            titlebar: Titlebar::Inset,
            caption_height: Some(screens::shell::TITLE_BAR.into()),
            frame_autosave: Some("principale".into()),
            ..Default::default()
        })
        .run(move |cx| {
            let (opening, frames) = (Rc::new(native::Opening::in_place(!hidden)), cx.frames.clone());
            if !hidden {
                cx.tasks.spawn(with!([opening] async move {
                    // The sleep ends once that frame is drawn.
                    frames.next().await;
                    zgx::timer::sleep(Duration::from_millis(30)).await;
                    opening.show();
                }));
                cx.tasks.spawn(with!([opening] async move {
                    // Shown by then, whatever became of the first frame.
                    zgx::timer::sleep(Duration::from_secs(2)).await;
                    opening.show();
                }));
            }
            register_theme(cx.ui.theme());
            // Ctrl + F goes to the app's own search.
            cx.ui.set_find_in_page(false);
            let (runtime, tasks) = (cx.ui.runtime.clone(), Tasks::from(&cx.tasks));
            let preferences = Preferences::new(data.clone(), &runtime);
            let (stage, app) = match start(&preferences, &runtime, &tasks) {
                Ok(started) => started,
                Err(error) => (stopped(&error), Rc::new(|| None) as Mails),
            };
            let notices = Notices::default();
            let tray: Rc<RefCell<Option<Tray>>> = Rc::default();
            let let_go = with!([app, notices, tray] move || {
                tray.take();
                if let Some(app) = app() {
                    app.let_go();
                }
                // A click on one would open nothing.
                notices.clear();
            });
            let windows = cx.windows.clone();
            let end: Rc<dyn Fn()> = Rc::new(with!([let_go] move || {
                let_go();
                windows.quit();
            }));
            // Not before the mails to send have left, or the person was told.
            let may_close = with!([app, end] move || app().is_none_or(|app| app.may_close(end.clone())));
            preferences.quit.replace(Some(Rc::new(with!([may_close, end] move || {
                if may_close() {
                    end();
                }
            }))));
            let window = cx.window.clone();
            tray.replace(Tray::new(with!([window, may_close, end, tasks] move |asked| {
                // Later: Windows is waiting for the end of its message.
                tasks.spawn(with!([window, may_close, end] async move {
                    match asked {
                        Asked::Quit if may_close() => end(),
                        // Asked to quit too: the window says what it waits for.
                        Asked::Open | Asked::Quit => notices::bring_back(&window),
                    }
                }));
            })));
            let active = cx.ui.observe_window_active();
            let settled = runtime.effect(with!([active, opening, tasks] move || {
                if active.get() {
                    tasks.spawn(with!([active, opening] async move {
                        zgx::timer::sleep(Duration::from_secs(2)).await;
                        // Started hidden, it waits to be shown for good.
                        if active.with_untracked(|active| *active) {
                            opening.done();
                        }
                    }));
                }
            }));
            let desk = Desk {
                data,
                app: app.clone(),
                window: window.clone(),
                active,
                tasks: tasks.clone(),
                preferences: preferences.clone(),
            };
            cx.on_close_requested(with!([window] move || {
                // Kept for as long as the window.
                let _ = &settled;
                let stays = preferences.background.with_untracked(|on| *on);
                if stays {
                    window.set_visible(false);
                }
                !stays && may_close()
            }));
            cx.on_closed(let_go);
            front.replace(Some((window, app)));
            follow();
            let outlined = with!([tasks] move |_| {
                tasks.spawn(async {
                    // The window is there once it has drawn.
                    zgx::timer::sleep(Duration::from_millis(50)).await;
                    native::outline();
                });
            });
            let size = ui::WindowSize(cx.viewport.clone());
            cx.render(provide(
                size,
                column()
                    .w_full()
                    .h_full()
                    .items_stretch()
                    .bg(ui::BACKGROUND)
                    .text_color(ui::TEXT)
                    .font_family(ui::SANS)
                    .text_size(14.)
                    .on_mount(outlined)
                    .child(stage)
                    .child(notices.watch(desk)),
            ));
        })?;
    Ok(())
}

/// The window, and what gives the mails it shows once there are some.
type Front = (WindowHandle, Mails);
type Mails = Rc<dyn Fn() -> Option<App>>;

/// What fills the window, from now until it closes, and what gives its mails.
fn start(preferences: &Rc<Preferences>, runtime: &Runtime, tasks: &Tasks) -> Result<(View, Mails), String> {
    if std::env::var_os("MAIL_DEMO").is_some() {
        let boxes = (1..=ACCOUNTS).map(|number| Arc::new(Demo::new(number, clock::now)) as Arc<dyn Mailbox>);
        let accounts = Accounts::new(boxes.collect(), None).map_err(|error| error.to_string())?;
        let exits =
            Exits { add: Rc::new(|_| {}), sign_in: Rc::new(|_| {}), leave: Rc::new(|_| {}), erase: Rc::new(|| {}) };
        let app = App::new(accounts, Layout::open(None, runtime), preferences.clone(), runtime, tasks, exits)?;
        return Ok((screens::shell::shell(&app), Rc::new(move || Some(app.clone()))));
    }
    let data = data_folder().ok_or("Le dossier de l'appli est introuvable.")?;
    std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    files::forget(&data);
    // The program may have moved, or the commands changed.
    if commands::has_skill()
        && let Ok(program) = std::env::current_exe()
        && let Err(error) = commands::install_skill(&program)
    {
        eprintln!("{error}");
    }
    let session = Session::new(Homes { tools: carried::tools(&data)?, data }, preferences.clone(), runtime, tasks)?;
    let shown = with!([session] move || session.stage.get());
    let app = with!([session] move || session.app());
    let view = switch(shown, move |stage, _| match stage {
        Stage::Connect => screens::connect::connect(&session),
        Stage::Mails(app) => screens::shell::shell(&app),
        Stage::Stopped(error) => stopped(&error),
        Stage::Erasing => screens::erased::erasing(),
        Stage::Erased(left) => screens::erased::erased(&session, left.as_deref()),
    });
    Ok((view.flex_col().items_stretch().w_full().h_full(), Rc::new(app)))
}

fn stopped(error: &str) -> View {
    ui::empty(ui::Icon::Alert, "Impossible d'ouvrir la boîte mail", error)
}

/// The colours of what zgx draws itself: fields, tooltips, scrollbars.
fn register_theme(themes: &Themes) {
    themes.register(
        theme::Theme::new(THEME, ThemeKind::Dark)
            .extending(theme::DARK)
            .with(tok::BACKGROUND, ui::BACKGROUND)
            // Light enough for the blurred mails to be made out.
            .with(tok::BACKDROP, ui::fade(ui::SHADOW, 0.35))
            .with(tok::SURFACE_BASE, ui::BACKGROUND)
            .with(tok::SURFACE_RAISED, ui::CARD)
            .with(tok::SURFACE_OVERLAY, ui::BACKGROUND)
            .with(tok::TEXT_PRIMARY, ui::TEXT)
            .with(tok::TEXT_SECONDARY, ui::MUTED)
            .with(tok::BUTTON_BG, ui::CARD)
            .with(tok::INPUT_BG, ui::CARD)
            .with(tok::BUTTON_HOVER, rgba(0))
            .with(tok::BUTTON_PRESSED, rgba(0))
            .with(tok::BORDER, ui::BORDER)
            .with(tok::BORDER_SUBTLE, ui::LINE)
            .with(tok::ACCENT, ui::PRIMARY)
            .with(tok::ACCENT_HOVER, ui::PRIMARY_HOVER)
            .with(tok::ACCENT_TEXT, ui::ON_PRIMARY)
            .with(tok::DANGER, ui::DANGER)
            .with(tok::SCROLLBAR_THUMB, ui::RAISED_MORE)
            .with(tok::SCROLLBAR_THUMB_ACTIVE, ui::FAINT)
            .with(tok::MENU_BG, ui::CARD)
            .with(tok::MENU_HOVER, ui::RAISED_MORE)
            .with(tok::SCROLLBAR_TRACK, rgba(0))
            .with(tok::SELECTION, ui::fade(ui::PRIMARY, 0.35))
            .with(tok::FOCUS_RING, ui::fade(ui::PRIMARY, 0.7)),
    );
    if let Err(error) = themes.set(THEME) {
        eprintln!("{error:?}");
    }
}

pub fn data_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("MAIL_DOSSIER") {
        return Some(folder.into());
    }
    if cfg!(windows) {
        return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("mail-native"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/mail-native"))
}
