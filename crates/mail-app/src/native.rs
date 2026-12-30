//! What zgx does not give of the window, asked of Windows itself. On the
//! interface's thread, which owns the window.

#[cfg(windows)]
mod opening;
#[cfg(windows)]
pub use opening::Opening;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
pub use tray::{Asked, Tray};

/// Elsewhere than on Windows, a maximized window comes as it should.
#[cfg(not(windows))]
pub struct Opening;

#[cfg(not(windows))]
impl Opening {
    pub fn in_place(_: bool) -> Self {
        Self
    }

    pub fn show(&self) {}

    pub fn done(&self) {}
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub enum Asked {
    Open,
    Quit,
}

/// Only Windows has the icon.
#[cfg(not(windows))]
pub struct Tray;

#[cfg(not(windows))]
impl Tray {
    pub fn new(_: impl Fn(Asked) + 'static) -> Option<Self> {
        None
    }
}

/// The window's own edge, as those inside it (`ui::EDGE`). Windows 11 only:
/// Windows 10 refuses, and keeps its edge.
#[cfg(windows)]
pub fn outline() {
    type Window = isize;
    /// `DWMWA_BORDER_COLOR`
    const BORDER_COLOR: u32 = 34;
    const EDGE: u32 = 0x0040_4040;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread: u32, each: unsafe extern "system" fn(Window, isize) -> i32, data: isize) -> i32;
        fn IsWindowVisible(window: Window) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(window: Window, attribute: u32, value: *const u32, size: u32) -> i32;
    }

    unsafe extern "system" fn each(window: Window, _: isize) -> i32 {
        // SAFETY: Windows hands a window of this thread, and reads four bytes
        // from a constant that outlives the call.
        unsafe {
            if IsWindowVisible(window) != 0 {
                DwmSetWindowAttribute(window, BORDER_COLOR, &EDGE, 4);
            }
        }
        1
    }
    // SAFETY: `each` has the signature Windows asks for and keeps nothing.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), each, 0) };
}

#[cfg(not(windows))]
pub fn outline() {}

/// Has `take` hear the "back" button of the mouse before the page of a mail,
/// which keeps every button for itself. It tells whether it took it; from
/// there, it can only ask for more to be done later. To be called again once a
/// page is shown: the last one to listen is the first to hear.
#[cfg(windows)]
pub fn on_back(take: impl Fn() -> bool + 'static) {
    use std::cell::RefCell;

    type Window = isize;
    type Procedure = unsafe extern "system" fn(Window, u32, usize, isize, usize, usize) -> isize;
    const BUTTON_DOWN: u32 = 0x020B;
    const BUTTON_TWICE: u32 = 0x020D;
    const DESTROYED: u32 = 0x0082;
    /// Of this procedure, among those of the window.
    const NUMBER: usize = 0x4d61;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread: u32, each: unsafe extern "system" fn(Window, isize) -> i32, data: isize) -> i32;
        fn IsWindowVisible(window: Window) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn SetWindowSubclass(window: Window, procedure: Procedure, number: usize, data: usize) -> i32;
        fn RemoveWindowSubclass(window: Window, procedure: Procedure, number: usize) -> i32;
        fn DefSubclassProc(window: Window, message: u32, wparam: usize, lparam: isize) -> isize;
    }

    thread_local! {
        static TAKE: RefCell<Option<Box<dyn Fn() -> bool>>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn hear(
        window: Window,
        message: u32,
        wparam: usize,
        lparam: isize,
        _: usize,
        _: usize,
    ) -> isize {
        let is_back = (wparam >> 16) & 0xffff == 1;
        let taken = match message {
            BUTTON_DOWN | BUTTON_TWICE if is_back => TAKE.with_borrow(|take| take.as_ref().is_some_and(|take| take())),
            _ => false,
        };
        // SAFETY: the window and the message are those Windows handed, and the
        // procedure is one of the window's.
        unsafe {
            if message == DESTROYED {
                RemoveWindowSubclass(window, hear, NUMBER);
            }
            if taken { 1 } else { DefSubclassProc(window, message, wparam, lparam) }
        }
    }

    unsafe extern "system" fn each(window: Window, _: isize) -> i32 {
        // SAFETY: a window of this thread; `hear` stays for as long as the app.
        unsafe {
            if IsWindowVisible(window) != 0 {
                RemoveWindowSubclass(window, hear, NUMBER);
                SetWindowSubclass(window, hear, NUMBER, 0);
            }
        }
        1
    }
    TAKE.with(|held| held.replace(Some(Box::new(take))));
    // SAFETY: `each` has the signature Windows asks for and keeps nothing.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), each, 0) };
}

#[cfg(not(windows))]
pub fn on_back(_: impl Fn() -> bool + 'static) {}

/// What Windows reads to show a notification with a button for this code.
#[cfg_attr(not(windows), allow(dead_code))]
fn toast(title: &str, body: &str, code: &str, answer: &str) -> String {
    let safe = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>\
         <actions><action content=\"Copier {}\" arguments=\"{answer}\"/></actions></toast>",
        safe(title),
        safe(body),
        safe(code)
    )
}

/// Starts the app out of sight, with Windows.
pub const HIDDEN: &str = "--arriere-plan";

/// What Windows keeps of the app for the person signed in, and nobody else.
#[cfg(windows)]
mod registry {
    use std::{ffi::c_void, iter::once, ptr::null};

    const CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const TEXT: u32 = 1;
    /// `RRF_RT_REG_SZ`
    const ONLY_TEXT: u32 = 2;
    /// `RRF_RT_REG_DWORD`
    const ONLY_NUMBER: u32 = 0x10;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegSetKeyValueW(
            key: isize,
            path: *const u16,
            name: *const u16,
            kind: u32,
            value: *const c_void,
            bytes: u32,
        ) -> i32;
        fn RegDeleteKeyValueW(key: isize, path: *const u16, name: *const u16) -> i32;
        fn RegDeleteTreeW(key: isize, path: *const u16) -> i32;
        fn RegGetValueW(
            key: isize,
            path: *const u16,
            name: *const u16,
            flags: u32,
            kind: *mut u32,
            value: *mut c_void,
            bytes: *mut u32,
        ) -> i32;
    }

    pub fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(once(0)).collect()
    }

    /// Makes the key too. No name: the value of the key itself.
    pub fn set(path: &str, name: &str, value: &str) -> bool {
        let (path, name, value) = (wide(path), wide(name), wide(value));
        // SAFETY: the texts end with a zero and outlive the call, and the size
        // is the one of the value, in bytes.
        unsafe {
            RegSetKeyValueW(
                CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                TEXT,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            ) == 0
        }
    }

    pub fn get(path: &str, name: &str) -> Option<String> {
        let (path, name) = (wide(path), wide(name));
        let mut value = [0_u16; 1024];
        let mut bytes = size_of_val(&value) as u32;
        // SAFETY: Windows writes no more than `bytes`, the size of `value`.
        let answer = unsafe {
            RegGetValueW(
                CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                ONLY_TEXT,
                null::<u32>().cast_mut(),
                value.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        let end = value.iter().position(|unit| *unit == 0)?;
        (answer == 0).then(|| String::from_utf16_lossy(&value[..end]))
    }

    pub fn number(path: &str, name: &str) -> Option<u32> {
        let (path, name) = (wide(path), wide(name));
        let mut value = 0_u32;
        let mut bytes = size_of::<u32>() as u32;
        // SAFETY: Windows writes no more than `bytes`, the size of `value`.
        let answer = unsafe {
            RegGetValueW(
                CURRENT_USER,
                path.as_ptr(),
                name.as_ptr(),
                ONLY_NUMBER,
                null::<u32>().cast_mut(),
                (&raw mut value).cast(),
                &mut bytes,
            )
        };
        (answer == 0).then_some(value)
    }

    /// Whether it is gone, or never was.
    pub fn remove(path: &str, name: &str) -> bool {
        let (wide_path, wide_name) = (wide(path), wide(name));
        // SAFETY: both texts end with a zero and outlive the call.
        let gone = unsafe { RegDeleteKeyValueW(CURRENT_USER, wide_path.as_ptr(), wide_name.as_ptr()) == 0 };
        gone || get(path, name).is_none()
    }

    /// Removes a key and all it holds. Whether it is gone, or never was.
    pub fn remove_all(path: &str) -> bool {
        const NOT_FOUND: i32 = 2;
        let path = wide(path);
        // SAFETY: the text ends with a zero and outlives the call.
        matches!(unsafe { RegDeleteTreeW(CURRENT_USER, path.as_ptr()) }, 0 | NOT_FOUND)
    }
}

#[cfg(windows)]
mod known {
    use super::{HIDDEN, registry::*};
    use std::{fs, path::Path, ptr::null, sync::Mutex};
    use windows::{
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{
            NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
        },
        core::{HSTRING, IInspectable, Interface, Result},
    };
    use zgx::platform::{Notification, NotifyError};

    const NAME: &str = "Mail Native";
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const KIND: &str = "MailNative.mailto";
    const CLASS: &str = r"Software\Classes\MailNative.mailto";
    const CLIENT: &str = r"Software\Clients\Mail\Mail Native";
    const ABLE: &str = r"Software\Clients\Mail\Mail Native\Capabilities";
    const APPS: &str = r"Software\RegisteredApplications";
    const CHOSEN: &str = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\mailto\UserChoice";

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            verb: *const u16,
            file: *const u16,
            parameters: *const u16,
            folder: *const u16,
            show: i32,
        ) -> isize;
    }

    fn program() -> Option<String> {
        Some(std::env::current_exe().ok()?.to_str()?.to_owned())
    }

    pub fn start_with_windows(on: bool) -> bool {
        match (on, program()) {
            (true, Some(program)) => set(RUN, NAME, &format!("\"{program}\" {HIDDEN}")),
            (true, None) => false,
            (false, _) => remove(RUN, NAME),
        }
    }

    fn register() -> bool {
        let Some(program) = program() else { return false };
        set(CLASS, "", "URL:mailto")
            && set(CLASS, "URL Protocol", "")
            && set(&format!(r"{CLASS}\DefaultIcon"), "", &format!("\"{program}\",0"))
            && set(&format!(r"{CLASS}\shell\open\command"), "", &format!("\"{program}\" \"%1\""))
            && set(ABLE, "ApplicationName", "Mail")
            && set(ABLE, "ApplicationDescription", "Tes mails, sur ce PC")
            && set(&format!(r"{ABLE}\URLAssociations"), "mailto", KIND)
            && set(APPS, NAME, ABLE)
    }

    pub fn offer_as_mail_client() -> bool {
        let page = wide("ms-settings:defaultapps?registeredAppUser=Mail%20Native");
        // SAFETY: the text ends with a zero and outlives the call; Windows
        // takes null for what is not given. 1 is `SW_SHOWNORMAL`.
        register() && unsafe { ShellExecuteW(0, null(), page.as_ptr(), null(), null(), 1) } > 32
    }

    pub fn is_mail_client() -> bool {
        get(CHOSEN, "ProgId").as_deref() == Some(KIND)
    }

    /// Where Windows looks for the name of the app over a notification.
    fn known_as() -> String {
        format!(r"Software\Classes\AppUserModelId\{}", crate::ID)
    }

    /// Gives the notifications the icon of the app, kept in this folder, and its
    /// name: zgx gives them that of the file, once, with the first one.
    pub fn dress_notices(data: &Path) {
        let icon = data.join("mail.png");
        let is_there = icon.exists() || fs::write(&icon, include_bytes!("../assets/mail.png")).is_ok();
        if let Some(icon) = icon.to_str().filter(|_| is_there) {
            set(&known_as(), "IconUri", icon);
        }
        set(&known_as(), "DisplayName", "Mail");
    }

    /// Those with a button, the latest last: Windows tells of a click only
    /// while they are held.
    static HELD: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
    const MOST_HELD: usize = 16;
    /// What Windows answers when the button was clicked, not the rest.
    const COPY: &str = "copier";

    /// Shows a notification with a button for this code. `clicked` hears
    /// whether it was the button, on a thread of Windows. The app must be known
    /// already: see `dress_notices`.
    pub fn notify_code(
        shown: &Notification,
        code: &str,
        clicked: impl Fn(bool) + Send + 'static,
    ) -> std::result::Result<(), NotifyError> {
        let failed = |error: windows::core::Error| NotifyError::Failed(error.message());
        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(crate::ID)).map_err(failed)?;
        // It may not know before the first one is shown.
        if notifier.Setting().is_ok_and(|setting| setting != NotificationSetting::Enabled) {
            return Err(NotifyError::Denied(String::new()));
        }
        let toast = with_button(shown, code, clicked).map_err(failed)?;
        notifier.Show(&toast).map_err(failed)?;
        let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        held.push(toast);
        let excess = held.len().saturating_sub(MOST_HELD);
        held.drain(..excess);
        Ok(())
    }

    fn with_button(
        shown: &Notification,
        code: &str,
        clicked: impl Fn(bool) + Send + 'static,
    ) -> Result<ToastNotification> {
        let page = XmlDocument::new()?;
        page.LoadXml(&HSTRING::from(super::toast(&shown.title, &shown.body, code, COPY)))?;
        let toast = ToastNotification::CreateToastNotification(&page)?;
        toast.SetTag(&HSTRING::from(shown.tag.as_deref().unwrap_or_default()))?;
        toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, what| {
            let what = what.ok().and_then(|what| what.cast::<ToastActivatedEventArgs>()?.Arguments());
            clicked(what.is_ok_and(|what| what == COPY));
            Ok(())
        }))?;
        Ok(toast)
    }

    /// Takes back the notifications still there. Asks Windows, which may take
    /// a while.
    pub fn clear_notices() {
        // Nothing to take back when the app never showed any.
        let _ = ToastNotificationManager::History().and_then(|history| history.ClearWithId(&HSTRING::from(crate::ID)));
    }

    /// Has Windows forget the app. It may start it no more, nor offer it.
    pub fn forget() -> bool {
        // All of them, even if one is refused.
        let outcomes = [
            start_with_windows(false),
            remove(APPS, NAME),
            remove_all(CLASS),
            remove_all(CLIENT),
            remove_all(&known_as()),
        ];
        // Windows writes this one itself, and holds nothing of a mail there.
        remove_all(&format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{}", crate::ID));
        outcomes.iter().all(|done| *done)
    }

    /// Has Windows forget where the window of this program was.
    pub fn forget_window(program: &str) {
        remove_all(&format!(r"Software\zgx\{program}"));
    }

    /// Follows the program where it is now.
    pub fn refresh(background: bool) {
        if background {
            start_with_windows(true);
        }
        if get(APPS, NAME).is_some() {
            register();
        }
    }
}

#[cfg(windows)]
pub use known::{
    clear_notices, dress_notices, forget, forget_window, is_mail_client, notify_code, offer_as_mail_client, refresh,
    start_with_windows,
};

#[cfg(not(windows))]
mod known {
    pub fn start_with_windows(_: bool) -> bool {
        true
    }

    pub fn offer_as_mail_client() -> bool {
        true
    }

    pub fn is_mail_client() -> bool {
        false
    }

    pub fn refresh(_: bool) {}

    pub fn dress_notices(_: &std::path::Path) {}

    pub fn notify_code(
        _: &zgx::platform::Notification,
        _: &str,
        _: impl Fn(bool) + Send + 'static,
    ) -> Result<(), zgx::platform::NotifyError> {
        Ok(())
    }

    pub fn clear_notices() {}

    pub fn forget() -> bool {
        true
    }

    pub fn forget_window(_: &str) {}
}

#[cfg(not(windows))]
pub use known::{
    clear_notices, dress_notices, forget, forget_window, is_mail_client, notify_code, offer_as_mail_client, refresh,
    start_with_windows,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mail_cannot_write_in_its_notification() {
        let page = toast("A & B", "<action content=\"x\"/>", "482913", "copier");
        assert!(page.contains("<text>A &amp; B</text><text>&lt;action content=&quot;x&quot;/&gt;</text>"), "{page}");
        assert!(
            page.contains("content=\"Copier 482913\" arguments=\"copier\"") && page.matches("<action ").count() == 1
        );
    }
}
