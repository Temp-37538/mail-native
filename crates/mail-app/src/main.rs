//! L'interface : une fenêtre zgx sur des boîtes mail, celles de `mail_store`. Avec
//! `MAIL_DEMO`, les boîtes fictives de `mail_data::demo`, sans aucun compte.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod carried;
mod clock;
mod layout;
mod motion;
mod native;
mod reply;
mod screens;
mod session;
mod toaster;
mod ui;

use app::{App, Exits};
use layout::Layout;
use mail_data::{
    Accounts, Mailbox,
    demo::{ACCOUNTS, Demo},
};
use mail_store::{Homes, commands};
use session::{Session, Stage};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::ExitCode,
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use zgx::{
    compose::prelude::*,
    reactive::Runtime,
    theme::{self, ThemeKind, Themes},
};
use zgx_desktop::{Application, FontData, TaskSpawner, Titlebar, WindowOptions};

const FONTS: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
];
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
    let mut application = Application::new().application_id("fr.temp37538.mail-native")?;
    for font in FONTS {
        application = application.font(FontData::new(Arc::<[u8]>::from(font))?);
    }
    application
        .window(WindowOptions {
            title: "Mail".into(),
            width: 1280.,
            height: 820.,
            min_size: Some((940., 600.)),
            titlebar: Titlebar::Inset,
            caption_height: Some(screens::shell::TITLE_BAR.into()),
            frame_autosave: Some("principale".into()),
            ..Default::default()
        })
        .run(move |cx| {
            register_theme(cx.ui.theme());
            // Ctrl + F goes to the app's own search.
            cx.ui.set_find_in_page(false);
            let (runtime, tasks) = (cx.ui.runtime.clone(), cx.tasks.clone());
            let stage = match start(&runtime, &tasks) {
                Ok(view) => view,
                Err(error) => stopped(&error),
            };
            let outlined = with!([tasks] move |_| {
                tasks.spawn(async {
                    // The window is there once it has drawn.
                    zgx::timer::sleep(Duration::from_millis(50)).await;
                    native::outline();
                });
            });
            cx.render(
                column()
                    .w_full()
                    .h_full()
                    .items_stretch()
                    .bg(ui::BACKGROUND)
                    .text_color(ui::TEXT)
                    .font_family(ui::SANS)
                    .text_size(14.)
                    .on_mount(outlined)
                    .child(stage),
            );
        })?;
    Ok(())
}

/// What fills the window, from now until it closes.
fn start(runtime: &Runtime, tasks: &TaskSpawner) -> Result<View, String> {
    if std::env::var_os("MAIL_DEMO").is_some() {
        let boxes = (1..=ACCOUNTS).map(|number| Arc::new(Demo::new(number, clock::now)) as Arc<dyn Mailbox>);
        let accounts = Accounts::new(boxes.collect(), None).map_err(|error| error.to_string())?;
        let exits = Exits { add: Rc::new(|| {}), sign_in: Rc::new(|_| {}), leave: Rc::new(|_| {}) };
        let app = App::new(accounts, Layout::open(None, runtime), runtime, tasks, exits)?;
        return Ok(screens::shell::shell(&app));
    }
    let data = data_folder().ok_or("Le dossier de l'appli est introuvable.")?;
    std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
    // The program may have moved, or the commands changed.
    if commands::has_skill()
        && let Ok(program) = std::env::current_exe()
        && let Err(error) = commands::install_skill(&program)
    {
        eprintln!("{error}");
    }
    let session = Session::new(Homes { tools: carried::tools(&data)?, data }, runtime, tasks)?;
    let shown = with!([session] move || session.stage.get());
    let view = switch(shown, move |stage, _| match stage {
        Stage::Connect => screens::connect::connect(&session),
        Stage::Mails(app) => screens::shell::shell(&app),
        Stage::Stopped(error) => stopped(&error),
    });
    Ok(view.flex_col().items_stretch().w_full().h_full())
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
            .with(tok::SCROLLBAR_TRACK, rgba(0))
            .with(tok::SELECTION, ui::fade(ui::PRIMARY, 0.35))
            .with(tok::FOCUS_RING, ui::fade(ui::PRIMARY, 0.7)),
    );
    if let Err(error) = themes.set(THEME) {
        eprintln!("{error:?}");
    }
}

fn data_folder() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("MAIL_DOSSIER") {
        return Some(folder.into());
    }
    if cfg!(windows) {
        return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("mail-native"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/mail-native"))
}
