//! Seeing through the window: what really lies behind it, other windows included. The picture is taken
//! off the screen with this window left out of it, which nobody notices on the monitor; it is never
//! kept or sent anywhere. Windows only, from Windows 10 version 2004 on.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::backdrop::Order;

/// This system can't leave a window out of a picture.
static NEVER: AtomicBool = AtomicBool::new(false);

/// Whether it can be had here.
pub fn possible() -> bool {
    cfg!(windows) && !NEVER.load(Relaxed)
}

/// What the window wants to see behind it.
#[derive(Clone, PartialEq)]
pub struct Wish {
    pub order: Order,
    /// Moving pictures, for which the window has to stay out of all pictures: screenshots and shared
    /// screens don't show it then.
    pub live: bool,
}

#[cfg(windows)]
pub use here::{start, stop, wish};

#[cfg(not(windows))]
pub fn wish(_: Option<Wish>) {}
#[cfg(not(windows))]
pub fn stop() {}

#[cfg(windows)]
mod here {
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering::{Relaxed, SeqCst};
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmFlush, DwmGetWindowAttribute};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC,
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ReleaseDC, SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GW_HWNDNEXT, GW_HWNDPREV, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindow, IsWindowVisible, SetWindowDisplayAffinity,
        WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_TRANSPARENT,
    };

    use super::{NEVER, Wish};
    use crate::{backdrop, eye, glass};

    static WISH: Mutex<Option<Wish>> = Mutex::new(None);
    static CHANGED: Condvar = Condvar::new();
    /// The app is about to end, and whether the thread is still at it.
    static STOP: AtomicBool = AtomicBool::new(false);
    static BUSY: AtomicBool = AtomicBool::new(false);
    /// How often it looks whether something behind the window is different, and how often a live
    /// picture is taken.
    const LOOK: Duration = Duration::from_millis(400);
    const LIVE: Duration = Duration::from_micros(15_500);
    /// The same where the graphics card's own pictures can't be had, which is a lot more work.
    const SLOW: Duration = Duration::from_millis(40);
    /// How long to wait before the card is asked again, after the screen was locked or its settings changed.
    const AGAIN: Duration = Duration::from_secs(1);
    /// A still picture gets old even when no window moved: pages load and lists scroll.
    const OLD: Duration = Duration::from_secs(4);
    /// How far around the window a live picture reaches, for what the rim bends in.
    const AROUND: i32 = 260;

    /// Says what is wanted from now on, or that nothing is.
    pub fn wish(new: Option<Wish>) {
        let mut wish = WISH.lock().unwrap();
        if *wish != new {
            *wish = new;
            CHANGED.notify_one();
        }
    }

    /// Ends the looking, and waits a moment until it has: Windows may never get done with a program
    /// that ends while it is talking to the graphics card.
    pub fn stop() {
        {
            let _wish = WISH.lock().unwrap();
            STOP.store(true, SeqCst);
            CHANGED.notify_one();
        }
        let since = Instant::now();
        while BUSY.load(SeqCst) && since.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Starts the thread that looks behind the window `window`, and wakes `ctx` for each picture.
    pub fn start(window: isize, ctx: egui::Context) {
        BUSY.store(true, SeqCst);
        let made = std::thread::Builder::new().name("see through".into()).spawn(move || {
            watch(window as HWND, &ctx);
            BUSY.store(false, SeqCst);
        });
        if made.is_err() {
            BUSY.store(false, SeqCst);
            NEVER.store(true, Relaxed);
        }
    }

    fn watch(window: HWND, ctx: &egui::Context) {
        let (mut done, mut seen, mut taken): (Option<Wish>, u64, Option<Instant>) = (None, 0, None);
        let mut hidden = false;
        let mut live = Live::default();
        loop {
            let now = {
                let wish = WISH.lock().unwrap();
                if STOP.load(SeqCst) {
                    return;
                }
                match wish.as_ref() {
                    Some(w) => {
                        // A new wish is seen to at once, and what moves has a pace of its own.
                        if done.as_ref() == Some(w) && !w.live { CHANGED.wait_timeout(wish, LOOK).unwrap().0.clone() } else { wish.clone() }
                    }
                    None => {
                        if std::mem::take(&mut hidden) {
                            leave_out(window, false);
                        }
                        (done, taken) = (None, None);
                        live = Live::default();
                        CHANGED.wait(wish).unwrap().clone()
                    }
                }
            };
            let Some(now) = now else { continue };
            // SAFETY: only asks about a window, which may be gone.
            if unsafe { IsWindow(window) } == 0 {
                return;
            }
            if hidden && !now.live {
                leave_out(window, false);
                hidden = false;
                live = Live::default();
            }
            let Some(place) = shown(window) else {
                std::thread::sleep(LOOK / 2);
                continue;
            };
            // Windows over this one would be in the picture. The last one stays until they are gone.
            // Asking takes a while, so a live picture does so now and then.
            if live.asked.is_none_or(|t| t.elapsed() > LOOK / 4) {
                live.asked = Some(Instant::now());
                live.covered = covered(window, &place);
            }
            if !now.live {
                live.asked = None;
            }
            if live.covered {
                std::thread::sleep(LOOK / 2);
                continue;
            }
            let others = if now.live { 0 } else { signature(window) };
            let fresh = done.as_ref() != Some(&now);
            if !now.live && !fresh && others == seen && taken.is_some_and(|t| t.elapsed() < OLD) {
                continue;
            }
            if !hidden {
                if !leave_out(window, true) {
                    NEVER.store(true, Relaxed);
                    ctx.request_repaint();
                    return;
                }
                // The screen is drawn once without it.
                // SAFETY: waits for the next pictures of the desktop.
                unsafe {
                    DwmFlush();
                    DwmFlush();
                }
                hidden = true;
            }
            if now.live {
                live.step(window, &place, &now, fresh, ctx);
                done = Some(now);
                continue;
            }
            let area = monitor(window);
            let pixels = picture(&area);
            leave_out(window, false);
            hidden = false;
            if let Some(pixels) = pixels {
                show(backdrop::halved(&pixels, (area.right - area.left) as usize, (area.bottom - area.top) as usize), &area, &now, ctx);
            }
            (done, seen, taken) = (Some(now), others, Some(Instant::now()));
        }
    }

    fn show((pixels, w, h): (Vec<u8>, usize, usize), area: &RECT, wish: &Wish, ctx: &egui::Context) {
        let at = [area.left, area.top, area.right - area.left, area.bottom - area.top];
        glass::show(backdrop::from_screen(pixels, w, h, at, &wish.order));
        ctx.request_repaint();
    }

    /// What a live picture needs from one to the next.
    #[derive(Default)]
    struct Live {
        /// Looks at the monitor with this handle.
        eye: Option<(isize, eye::Eye)>,
        /// When that last failed.
        failed: Option<Instant>,
        tries: u32,
        asked: Option<Instant>,
        covered: bool,
        /// The last picture and where it was: the same one again isn't worth drawing.
        last: Vec<u8>,
        at: [i32; 4],
        shown: Option<Instant>,
    }

    impl Live {
        fn step(&mut self, window: HWND, place: &RECT, wish: &Wish, fresh: bool, ctx: &egui::Context) {
            let all = monitor(window);
            let a = RECT {
                left: (place.left - AROUND).max(all.left),
                top: (place.top - AROUND).max(all.top),
                right: (place.right + AROUND).min(all.right),
                bottom: (place.bottom + AROUND).min(all.bottom),
            };
            // Whole pairs of pixels, counted from the monitor's corner: nothing flickers as the window moves.
            let (x, y) = ((a.left - all.left) & !1, (a.top - all.top) & !1);
            let (w, h) = ((a.right - all.left - x) & !1, (a.bottom - all.top - y) & !1);
            if w < 4 || h < 4 {
                return std::thread::sleep(LOOK / 4);
            }
            // Another wish needs a picture even of the same.
            if fresh {
                self.at = [0; 4];
            }
            let area = RECT { left: all.left + x, top: all.top + y, right: all.left + x + w, bottom: all.top + y + h };
            let at = [area.left, area.top, w, h];
            // SAFETY: which monitor a window is on.
            let handle = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) } as isize;
            if self.eye.as_ref().is_some_and(|(on, _)| *on != handle) {
                self.eye = None;
            }
            if self.eye.is_none() && self.failed.is_none_or(|t| t.elapsed() > AGAIN * self.tries) {
                match eye::Eye::open(handle) {
                    Ok(eye) => (self.eye, self.failed) = (Some((handle, eye)), None),
                    // Some never can: those are asked less and less.
                    Err(_) => (self.failed, self.tries) = (Some(Instant::now()), (self.tries * 2).clamp(1, 60)),
                }
            }
            let got = match &mut self.eye {
                Some((_, eye)) => match eye.look(if eye.ready() && at != self.at { 0 } else { 30 }) {
                    Ok(new) if new || eye.ready() && at != self.at => eye.half([x as u32, y as u32, w as u32, h as u32]),
                    Ok(_) => return,
                    Err(e) => Err(e),
                }
                .map_err(|_| (self.eye, self.failed) = (None, Some(Instant::now())))
                .ok(),
                None => picture(&area).map(|px| backdrop::halved(&px, w as usize, h as usize).0),
            };
            if let Some(pixels) = got.filter(|px| at != self.at || *px != self.last) {
                if self.eye.is_some() {
                    self.tries = 0;
                }
                self.last.clone_from(&pixels);
                self.at = at;
                show((pixels, w as usize / 2, h as usize / 2), &area, wish, ctx);
            }
            // Not faster than the eye follows.
            let pace = if self.eye.is_some() { LIVE } else { SLOW };
            if let Some(rest) = self.shown.and_then(|t| pace.checked_sub(t.elapsed())) {
                std::thread::sleep(rest);
            }
            self.shown = Some(Instant::now());
        }
    }

    fn leave_out(window: HWND, out: bool) -> bool {
        // SAFETY: a setting of this program's own window.
        unsafe { SetWindowDisplayAffinity(window, if out { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) != 0 }
    }

    fn monitor(window: HWND) -> RECT {
        let none = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: none, rcWork: none, dwFlags: 0 };
        // SAFETY: `info` is ours, with its size filled in.
        unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info) };
        info.rcMonitor
    }

    /// Where a window is, if it can be seen at all.
    fn shown(window: HWND) -> Option<RECT> {
        let mut place = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        let mut cloaked = 0u32;
        // SAFETY: questions about a window, answered into our own variables.
        let there = unsafe {
            DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
            IsWindowVisible(window) != 0 && IsIconic(window) == 0 && GetWindowRect(window, &mut place) != 0
        };
        (there && cloaked == 0 && place.right > place.left && place.bottom > place.top).then_some(place)
    }

    fn meet(a: &RECT, b: &RECT) -> bool {
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
    }

    /// The windows from `window` on, upwards or downwards.
    fn next(window: HWND, way: u32) -> impl Iterator<Item = HWND> {
        // SAFETY: asks for the neighbour; one that has just gone answers nothing.
        let step = move |w: HWND| Some(unsafe { GetWindow(w, way) }).filter(|w| !w.is_null());
        std::iter::successors(step(window), move |w| step(*w)).take(600)
    }

    fn covered(window: HWND, place: &RECT) -> bool {
        // Layers that let clicks through, such as falling snow, don't count.
        // SAFETY: a question about a window.
        let solid = |w: HWND| unsafe { GetWindowLongPtrW(w, GWL_EXSTYLE) } as u32 & WS_EX_TRANSPARENT == 0;
        next(window, GW_HWNDPREV).any(|w| solid(w) && shown(w).is_some_and(|r| meet(&r, place)))
    }

    /// A number that changes when a window behind this one comes, goes, moves or changes places.
    fn signature(window: HWND) -> u64 {
        use std::hash::{Hash, Hasher};
        let all = monitor(window);
        let mut sum = std::collections::hash_map::DefaultHasher::new();
        (all.left, all.top).hash(&mut sum);
        for other in next(window, GW_HWNDNEXT) {
            if let Some(r) = shown(other).filter(|r| meet(r, &all)) {
                (other as isize, r.left, r.top, r.right, r.bottom).hash(&mut sum);
            }
        }
        sum.finish()
    }

    /// `area` of the screen, as BGRA.
    fn picture(area: &RECT) -> Option<Vec<u8>> {
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        if w < 2 || h < 2 {
            return None;
        }
        // SAFETY: the usual way to copy the screen into a bitmap of our own; `bits` holds w x h x 4 bytes
        // until the bitmap is deleted, and everything is given back.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // From the top down.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            let mut pixels = None;
            if !bitmap.is_null() && !bits.is_null() {
                let before = SelectObject(memory, bitmap);
                if BitBlt(memory, 0, 0, w, h, screen, area.left, area.top, SRCCOPY) != 0 {
                    GdiFlush();
                    pixels = Some(std::slice::from_raw_parts(bits.cast::<u8>(), w as usize * h as usize * 4).to_vec());
                }
                SelectObject(memory, before);
                DeleteObject(bitmap);
            }
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
            pixels
        }
    }
}
