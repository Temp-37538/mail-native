//! What zgx does not give of the window, asked of Windows itself. On the
//! interface's thread, which owns the window.

/// The window's own edge in white, as the borders inside it. Windows 11 only:
/// Windows 10 refuses, and keeps its edge.
#[cfg(windows)]
pub fn outline() {
    type Window = isize;
    /// `DWMWA_BORDER_COLOR`
    const BORDER_COLOR: u32 = 34;
    const WHITE: u32 = 0x00ff_ffff;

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
                DwmSetWindowAttribute(window, BORDER_COLOR, &WHITE, 4);
            }
        }
        1
    }
    // SAFETY: `each` has the signature Windows asks for and keeps nothing.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), each, 0) };
}

#[cfg(not(windows))]
pub fn outline() {}
