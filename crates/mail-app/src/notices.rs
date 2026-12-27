//! The notifications of Windows: shown unless the window is in front, gone
//! once it is, and a click on one brings the window to its mail.
use crate::{Mails, native, preferences::Preferences, tasks::Tasks, with};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    thread,
};
use zgx::{
    compose::prelude::*,
    platform::{Notification, NotifyError, PlatformService},
    reactive::Signal,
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
                let notify = with!([desk, shown] move |notices: Vec<Notification>| {
                    if desk.active.with_untracked(|active| *active) {
                        return;
                    }
                    if let Some(data) = &desk.data {
                        native::dress_notices(Path::new(data));
                    }
                    shown.set(true);
                    let show = show(platform.clone(), notices, desk.app.clone(), failed.clone());
                    desk.tasks.spawn(show);
                });
                desk.preferences.notify.replace(Some(Rc::new(notify)));
            }
            div()
        })
    }
}

/// One after the other, for the latest to be on top.
async fn show(platform: Rc<PlatformService>, notices: Vec<Notification>, app: Mails, failed: Rc<Cell<bool>>) {
    for notice in notices {
        let Err(error) = platform.0.notify(notice).await else { continue };
        // Said once: it would be the same for each mail.
        if let Some(app) = app().filter(|_| !failed.replace(true)) {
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

/// Follows the clicks on them.
fn bring(desk: &Rc<Desk>, platform: &Rc<PlatformService>) {
    let (desk, platform) = (desk.clone(), platform.clone());
    desk.tasks.clone().spawn(async move {
        while let Some(tag) = platform.0.next_notification_click().await {
            desk.window.set_visible(true);
            desk.window.request_focus();
            if let Some(app) = (desk.app)() {
                app.show_told(&tag);
            }
        }
    });
}
