//! The icon of the app near the clock of Windows, for as long as it runs. zgx
//! has none: it is asked of Windows here, by a window that never shows.
use super::registry;
use std::{cell::RefCell, rc::Rc};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
                NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, Result, w},
};

/// What the person asked of the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    Open,
    Quit,
}

const CLASS: PCWSTR = w!("MailNativeTray");
/// How Windows tells of the mouse and the keyboard on the icon.
const TOUCHED: u32 = WM_APP + 1;
/// `NIN_KEYSELECT`
const CHOSEN_BY_KEY: u32 = NIN_SELECT + 1;
const OPEN: usize = 1;
const QUIT: usize = 2;
const AGAIN: usize = 1;
/// Before trying again, when the taskbar did not take the icon.
const WAIT: u32 = 5_000;
/// Of the icons the executable carries: see `build.rs`.
const FOR_DARK: usize = 2;
const FOR_LIGHT: usize = 3;
const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

struct Held {
    icon: HICON,
    /// What Windows says once the taskbar is there, again if it crashed.
    taskbar_is_there: u32,
    asked: Rc<dyn Fn(Asked)>,
}

thread_local! {
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// The icon is there until this is dropped, on the same thread.
pub struct Tray(HWND);

impl Tray {
    /// `asked` hears what is chosen, in the middle of a message of Windows: it
    /// can only ask for more to be done later.
    pub fn new(asked: impl Fn(Asked) + 'static) -> Option<Self> {
        let window = make_window().ok()?;
        // SAFETY: registers a name, given with its end.
        let taskbar_is_there = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        HELD.set(Some(Held { icon: HICON::default(), taskbar_is_there, asked: Rc::new(asked) }));
        place(window);
        Some(Self(window))
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let data = data(self.0);
        // SAFETY: the window is ours, from this thread, and the icon is let go
        // once Windows shows it no more.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = DestroyWindow(self.0);
            if let Some(held) = HELD.take() {
                let _ = DestroyIcon(held.icon);
            }
        }
    }
}

/// Not one for messages only: those are not told that the taskbar is back.
fn make_window() -> Result<HWND> {
    // SAFETY: the class and its name live as long as the program, and `hear`
    // has the signature Windows asks for.
    unsafe {
        let program: HINSTANCE = GetModuleHandleW(None)?.into();
        let class =
            WNDCLASSW { lpfnWndProc: Some(hear), hInstance: program, lpszClassName: CLASS, ..Default::default() };
        // Refused when it is known already: the window is then made all the same.
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("Mail"), WS_POPUP, 0, 0, 0, 0, None, None, Some(program), None)
    }
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

/// Puts the icon there, or the right one if it is there already.
fn place(window: HWND) {
    let Some(icon) = picture() else { return };
    let mut data = data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = TOUCHED;
    data.hIcon = icon;
    for (to, unit) in data.szTip.iter_mut().zip("Mail".encode_utf16()) {
        *to = unit;
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: Windows copies `data`, whose window and icon are ours. The icon
    // before this one is let go once it is replaced.
    unsafe {
        let there = Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
            || Shell_NotifyIconW(NIM_ADD, &data).as_bool() && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool();
        match there {
            true => {
                let _ = KillTimer(Some(window), AGAIN);
            }
            // As Windows starts, the taskbar may not answer yet.
            false => {
                SetTimer(Some(window), AGAIN, WAIT, None);
            }
        }
        let before = HELD.with_borrow_mut(|held| held.as_mut().map(|held| std::mem::replace(&mut held.icon, icon)));
        if let Some(before) = before.filter(|before| !before.is_invalid()) {
            let _ = DestroyIcon(before);
        }
    }
}

/// White on a dark taskbar, black on a light one, at the size it has there.
fn picture() -> Option<HICON> {
    let number = if registry::number(THEME, "SystemUsesLightTheme") == Some(1) { FOR_LIGHT } else { FOR_DARK };
    // SAFETY: a number stands for the name of what the program carries.
    unsafe {
        let program: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let dpi = FindWindowW(w!("Shell_TrayWnd"), None).map_or(0, |taskbar| GetDpiForWindow(taskbar));
        let size = GetSystemMetricsForDpi(SM_CXSMICON, if dpi == 0 { USER_DEFAULT_SCREEN_DPI } else { dpi });
        let icon = LoadImageW(Some(program), PCWSTR(number as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
        icon.ok().map(|icon| HICON(icon.0))
    }
}

/// What is chosen in the menu of the icon, opened at this place of the screen.
fn choose(window: HWND, x: i32, y: i32) -> Option<Asked> {
    // SAFETY: the menu is made, shown and let go here, on the thread of the
    // window. Without being in front, a click elsewhere would not close it.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, OPEN, w!("Ouvrir Mail"));
        let _ = AppendMenuW(menu, MF_STRING, QUIT, w!("Quitter"));
        // In bold: what a click on the icon does.
        let _ = SetMenuDefaultItem(menu, OPEN as u32, 0);
        let _ = SetForegroundWindow(window);
        let side = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        let how = side | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY;
        let chosen = TrackPopupMenu(menu, how, x, y, None, window, None).0 as usize;
        let _ = DestroyMenu(menu);
        match chosen {
            OPEN => Some(Asked::Open),
            QUIT => Some(Asked::Quit),
            _ => None,
        }
    }
}

unsafe extern "system" fn hear(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let tell = |what: Option<Asked>| {
        // Not held while it runs, nor while the menu is open.
        let asked = HELD.with_borrow(|held| held.as_ref().map(|held| held.asked.clone()));
        if let (Some(asked), Some(what)) = (asked, what) {
            asked(what);
        }
    };
    match message {
        TOUCHED => {
            match lparam.0 as u32 & 0xffff {
                NIN_SELECT | CHOSEN_BY_KEY => tell(Some(Asked::Open)),
                WM_CONTEXTMENU => {
                    // Signed: a screen may be left of the first one, or above.
                    let (x, y) = (wparam.0 as i16, (wparam.0 >> 16) as i16);
                    tell(choose(window, x.into(), y.into()));
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_TIMER if wparam.0 == AGAIN => {
            place(window);
            return LRESULT(0);
        }
        // The taskbar may have changed colour, or size.
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE | WM_DPICHANGED => place(window),
        _ if HELD.with_borrow(|held| held.as_ref().is_some_and(|held| held.taskbar_is_there == message)) => {
            place(window);
        }
        _ => {}
    }
    // SAFETY: forwards what Windows gave.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
