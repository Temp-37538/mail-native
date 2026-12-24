//! L'interface : une fenêtre zgx sur une boîte mail. Pour l'instant une
//! maquette, sur la boîte fictive de `mail_data::demo`.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod clock;
mod motion;
mod native;
mod reply;
mod screens;
mod toaster;
mod ui;

use app::App;
use mail_data::{Mailbox, demo::Demo};
use std::{path::PathBuf, sync::Arc};
use zgx::{
    compose::prelude::*,
    theme::{self, ThemeKind, Themes},
};
use zgx_desktop::{Application, FontData, Titlebar, WindowOptions};

const FONTS: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
];
const THEME: &str = "mail-sombre";

fn main() {
    // No console on Windows: an error at start is written to a file.
    if let Err(error) = run() {
        eprintln!("{error}");
        if let Some(folder) = data_folder() {
            let _ = std::fs::create_dir_all(&folder);
            let _ = std::fs::write(folder.join("erreur.txt"), error.to_string());
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    // The one line to change for the real mails.
    let mailbox: Arc<dyn Mailbox> = Arc::new(Demo::new(clock::now));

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
            match App::new(mailbox, cx) {
                Ok(app) => cx.render(screens::shell::shell(&app)),
                Err(error) => cx.render(
                    column()
                        .w_full()
                        .h_full()
                        .bg(ui::BACKGROUND)
                        .text_color(ui::TEXT)
                        .font_family(ui::SANS)
                        .child(ui::empty(ui::Icon::Alert, "Impossible d'ouvrir la boîte mail", &error)),
                ),
            };
        })?;
    Ok(())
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
    if cfg!(windows) {
        return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("mail-native"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share/mail-native"))
}
