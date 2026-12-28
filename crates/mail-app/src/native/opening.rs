//! A maximized window comes in place. As it plays its coming, Windows draws
//! such a window, which has no frame of its own, too high and too tall: the app
//! seemed to be flattened from the top once it was over. Shown at once instead,
//! it would be white until its first frame, so it waits for it. Hidden then
//! shown again, it does not move.
use std::cell::Cell;

type Window = isize;
type Hook = isize;

const WH_CBT: i32 = 5;
/// `HCBT_MINMAX`: a window is about to be maximized, or minimized.
const RESIZES: i32 = 1;
const SHOW_MAXIMIZED: isize = 3;
/// `DWMWA_TRANSITIONS_FORCEDISABLED`
const NO_TRANSITIONS: u32 = 3;
/// `DWMWA_CLOAK`: out of sight, though Windows holds it for shown.
const CLOAK: u32 = 13;

type OnEvent = unsafe extern "system" fn(i32, Window, isize) -> isize;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowsHookExW(kind: i32, call: OnEvent, module: isize, thread: u32) -> Hook;
    fn UnhookWindowsHookEx(hook: Hook) -> i32;
    fn CallNextHookEx(hook: Hook, code: i32, window: Window, detail: isize) -> isize;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}
#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(window: Window, attribute: u32, value: *const u32, size: u32) -> i32;
}

thread_local! {
    /// The window that does not play its coming.
    static STILL: Cell<Option<Window>> = const { Cell::new(None) };
    /// Whether the window is to be out of sight once maximized.
    static COVERS: Cell<bool> = const { Cell::new(false) };
}

/// Until it is `done`, the window of this thread maximizes without a move.
pub struct Opening(Cell<Option<Hook>>);

impl Opening {
    /// To be called before the window is made: zgx shows it at once. Not
    /// `covered`, the window has drawn before it shows.
    pub fn in_place(covered: bool) -> Self {
        COVERS.set(covered);
        // SAFETY: a hook on this thread alone, whose procedure is ours.
        let hook = unsafe { SetWindowsHookExW(WH_CBT, resizes, 0, GetCurrentThreadId()) };
        Self(Cell::new((hook != 0).then_some(hook)))
    }

    /// Once the window has something to show.
    pub fn show(&self) {
        COVERS.set(false);
        if let Some(window) = STILL.get() {
            set_attribute(window, CLOAK, 0);
        }
    }

    /// Once the window is there: it moves as the others from now on.
    pub fn done(&self) {
        self.show();
        if let Some(hook) = self.0.take() {
            // SAFETY: the hook `in_place` set, from the same thread.
            unsafe { UnhookWindowsHookEx(hook) };
        }
        if let Some(window) = STILL.take() {
            set_attribute(window, NO_TRANSITIONS, 0);
        }
    }
}

unsafe extern "system" fn resizes(code: i32, window: Window, detail: isize) -> isize {
    if code == RESIZES && detail & 0xffff == SHOW_MAXIMIZED {
        set_attribute(window, NO_TRANSITIONS, 1);
        STILL.set(Some(window));
        if COVERS.take() {
            set_attribute(window, CLOAK, 1);
        }
    }
    // SAFETY: forwards what Windows gave to the next procedure.
    unsafe { CallNextHookEx(0, code, window, detail) }
}

fn set_attribute(window: Window, attribute: u32, value: u32) {
    // SAFETY: the attribute is read from a local, given with its size.
    unsafe { DwmSetWindowAttribute(window, attribute, &value, size_of::<u32>() as u32) };
}
