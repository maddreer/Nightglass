//! Ending for good. A closed window is only gone once the whole program is, so nothing that is slow
//! to end, or never does, may keep it on the screen.

/// Takes the window off the screen, before everything else that is done on the way out.
#[cfg(windows)]
pub fn hide(window: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    // SAFETY: the program's own window, which is still there.
    unsafe { ShowWindow(window as _, SW_HIDE) };
}

/// Ends the program now. All there is to save has been saved.
#[cfg(windows)]
pub fn now() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: ends this very process. Unlike the usual way it doesn't ask every library first, one
    // of which may wait forever for a thread that is gone.
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    std::process::abort()
}

/// Ends the program in `after`, if it hasn't by then.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn soon(after: std::time::Duration) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        std::thread::sleep(after);
        now()
    });
}
