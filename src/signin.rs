//! TIDAL's sign-in page in a window of its own. TIDAL ends every sign-in at one fixed address, which
//! shows nothing useful in a browser; this window sees it coming, keeps it, and closes.
//!
//! The window is a second copy of the program (`nightglass sign-in <address>`), since the system's
//! web view and the app each want to run their own window loop. It prints the address and quits.

use anyhow::{Result, anyhow};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Icon, Window, WindowId};
use wry::{WebContext, WebView, WebViewBuilder};

struct SignIn {
    url: String,
    landing: &'static str,
    icon: Option<Icon>,
    context: WebContext,
    landed: EventLoopProxy<String>,
    /// The view goes before the window it is in.
    shown: Option<(WebView, Window)>,
    result: Result<Option<String>>,
}

impl SignIn {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let attributes =
            Window::default_attributes().with_title("Sign in to TIDAL").with_inner_size(LogicalSize::new(520.0, 760.0)).with_window_icon(self.icon.take());
        let window = events.create_window(attributes)?;
        let (landing, landed) = (self.landing, self.landed.clone());
        let view = WebViewBuilder::new_with_web_context(&mut self.context)
            // Nothing of the sign-in is left behind on disk.
            .with_incognito(true)
            .with_url(&self.url)
            .with_navigation_handler(move |url| {
                let arrived = url.starts_with(landing);
                if arrived {
                    let _ = landed.send_event(url);
                }
                !arrived
            })
            .build(&window)?;
        window.focus_window();
        self.shown = Some((view, window));
        Ok(())
    }
}

impl ApplicationHandler<String> for SignIn {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.shown.is_none()
            && let Err(e) = self.open(events)
        {
            self.result = Err(e);
            events.exit();
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, address: String) {
        self.result = Ok(Some(address));
        events.exit();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            events.exit();
        }
    }
}

/// Shows `url` until it leads to an address starting with `landing`, and returns that address, or
/// nothing when the window is closed first.
pub fn window(url: &str, landing: &'static str, icon: Option<Icon>) -> Result<Option<String>> {
    let events = EventLoop::<String>::with_user_event().build()?;
    let mut app = SignIn {
        url: url.into(),
        landing,
        icon,
        context: WebContext::new(Some(std::env::temp_dir().join("nightglass-sign-in"))),
        landed: events.create_proxy(),
        shown: None,
        result: Ok(None),
    };
    events.run_app(&mut app)?;
    app.result
}

/// Asks in a second copy of the program (see the top of this file), which this waits for.
pub fn ask(url: &str) -> Result<Option<String>> {
    let out = std::process::Command::new(std::env::current_exe()?).args(["sign-in", url]).stdin(std::process::Stdio::null()).output()?;
    if !out.status.success() {
        return Err(anyhow!("{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|address| !address.is_empty()))
}
