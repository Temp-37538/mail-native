//! The notifications of Windows: shown unless the window is in front, gone
//! once it is, and a click on one brings the window to its mail. A mail with a
//! code to sign in has a button that copies it, and leaves the window alone.
use crate::{Mails, arrivals::Notice, native, preferences::Preferences, tasks::Tasks, with};
use std::{cell::Cell, path::PathBuf, rc::Rc, thread};
use zgx::{
    compose::prelude::*,
    platform::{Notification, NotifyError, PlatformService},
    reactive::Signal,
    task::latest,
};
use zgx_desktop::WindowHandle;

/// What they need of the app.
pub struct Desk {
    /// The folder of the app. None for the fake mailboxes.
    pub data: Option<PathBuf>,
    pub app: Mails,
    pub window: WindowHandle,
    /// Whether the window is in front.
    pub active: Signal<bool>,
    pub tasks: Tasks,
    pub preferences: Rc<Preferences>,
}

impl Desk {
    /// Brings the window to what a notification was about.
    fn show(&self, tag: &str) {
        bring_back(&self.window);
        if let Some(app) = (self.app)() {
            app.show_told(tag);
        }
    }
}

/// In front, wherever it was: hidden, minimized or behind.
pub fn bring_back(window: &WindowHandle) {
    window.set_visible(true);
    window.set_minimized(false);
    window.request_focus();
}

#[derive(Clone, Default)]
pub struct Notices {
    /// Whether some may still be on the screen, or in the list of Windows.
    shown: Rc<Cell<bool>>,
}

impl Notices {
    /// Takes back those still there, before the app ends.
    pub fn clear(&self) {
        if self.shown.take() {
            native::clear_notices();
        }
    }

    /// Shows them from now on. Takes no place in the window.
    pub fn watch(&self, desk: Desk) -> View {
        let Self { shown } = self.clone();
        let desk = Rc::new(desk);
        component(move |cx| {
            // Those of a last time that was cut: a click would open nothing.
            thread::spawn(native::clear_notices);
            let active = desk.active.clone();
            cx.retain(cx.runtime().effect(with!([shown] move || {
                if active.get() && shown.take() {
                    thread::spawn(native::clear_notices);
                }
            })));
            if let Some(platform) = cx.try_service::<PlatformService>() {
                bring(&desk, &platform);
                let failed = Rc::new(Cell::new(false));
                let notify = with!([desk, shown] move |notices: Vec<Notice>| {
                    if desk.active.with_untracked(|active| *active) {
                        return;
                    }
                    shown.set(true);
                    let show = show(platform.clone(), notices, desk.clone(), failed.clone());
                    desk.tasks.spawn(show);
                });
                desk.preferences.notify.replace(Some(Rc::new(notify)));
            }
            div()
        })
    }
}

/// One after the other, for the latest to be on top.
async fn show(platform: Rc<PlatformService>, notices: Vec<Notice>, desk: Rc<Desk>, failed: Rc<Cell<bool>>) {
    for Notice { shown, code } in notices {
        let outcome = match (code, &desk.data) {
            // zgx has no buttons: Windows is asked for them here.
            (Some(code), Some(data)) if cfg!(windows) => {
                // Windows looks there before the first one.
                native::dress_notices(data);
                offer(&platform, shown, code, &desk).await
            }
            _ => platform.0.notify(shown).await,
        };
        if let Some(data) = &desk.data {
            native::dress_notices(data);
        }
        let Err(error) = outcome else { continue };
        // Said once: it would be the same for each mail.
        if let Some(app) = (desk.app)().filter(|_| !failed.replace(true)) {
            app.not_told(&match error {
                NotifyError::Denied(_) => {
                    "Elles sont coupées pour Mail dans les Paramètres de Windows, Système, Notifications.".to_owned()
                }
                other => other.to_string(),
            });
        }
        return;
    }
}

/// Shows one with a button that copies this code.
async fn offer(
    platform: &Rc<PlatformService>,
    shown: Notification,
    code: String,
    desk: &Rc<Desk>,
) -> Result<(), NotifyError> {
    let tag = shown.tag.clone().unwrap_or_default();
    let (click, mut clicked) = latest();
    let (tell, mut told) = latest();
    // Asks Windows, which may take a while.
    thread::spawn(with!([code] move || tell.send(native::notify_code(&shown, &code, move |copy| {
        click.send(copy);
    }))));
    let outcome = told.recv().await.unwrap_or_else(|| Err(NotifyError::Failed("Windows n'a pas répondu.".into())));
    if outcome.is_ok() {
        desk.tasks.spawn(with!([platform, desk] async move {
            while let Some(copy) = clicked.recv().await {
                // Not copied: the mail has it.
                if !copy || !platform.0.set_clipboard_text(code.clone()) {
                    desk.show(&tag);
                }
            }
        }));
    }
    outcome
}

/// Follows the clicks on them.
fn bring(desk: &Rc<Desk>, platform: &Rc<PlatformService>) {
    let (desk, platform) = (desk.clone(), platform.clone());
    desk.tasks.clone().spawn(async move {
        while let Some(tag) = platform.0.next_notification_click().await {
            desk.show(&tag);
        }
    });
}
