//! Approval for queries from the command line, on connections set to "Ask each time".
//!
//! A panel like 1Password's comes up over everything: which app asks (Terminal, Code, …), the
//! connection, the database and the query, with Deny and Touch ID inside it. macOS takes Touch ID
//! only for the app in front, so 1Client comes forward for the panel and hides again after.
//!
//! Show Data First runs a query that only reads before it is allowed: after Touch ID the panel
//! shows its result, and a second Touch ID sends that same result to the command.
//!
//! When macOS doesn't let 1Client come forward, the system's own Touch ID prompt (Touch ID, or the
//! Mac password where there is none) asks instead, naming the connection and showing the query. It
//! can come up any time from a plain process, so the app runs a copy of itself as one (`--confirm`);
//! ending that process (the command went away) takes the prompt down.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oneclient_core::QueryOutput;
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, oneshot};

use crate::AppState;

/// Unanswered requests are declined after this long.
const WAIT: Duration = Duration::from_secs(5 * 60);
const CONFIRM: &str = "--confirm";

/// A query waiting for the person at the Mac, as the panel shows it.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub connection: String,
    pub database: String,
    /// "PostgreSQL" or "MySQL".
    pub engine: String,
    pub environment: String,
    pub sql: String,
    /// The app the command runs in ("Terminal"), when known.
    pub requester: Option<String>,
    /// Its icon, as a PNG data URL.
    pub requester_icon: Option<String>,
}

/// Show Data First: the panel hands the command line's side a place for the result, and the query
/// runs there. Allowed afterwards, the command gets that same result, so the query runs once.
pub type Show = mpsc::Sender<oneshot::Sender<Result<QueryOutput, String>>>;

/// What the panel hears after Show Data First.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "stage", rename_all = "camelCase")]
pub enum Stage {
    /// Touch ID said yes; the query runs.
    Running,
    /// Its result, or why it couldn't run.
    Shown { output: Option<QueryOutput>, error: Option<String> },
}

/// The answer to one request, given once: by Touch ID, Deny, Escape or closing the panel. `None`
/// when the panel's Touch ID can't decide, so the system prompt should ask.
type Answer = Arc<Mutex<Option<oneshot::Sender<Option<bool>>>>>;

fn give(answer: &Answer, allowed: Option<bool>) {
    if let Some(tx) = answer.lock().unwrap().take() {
        let _ = tx.send(allowed);
    }
}

/// Open panels, by window label.
#[derive(Default)]
pub struct Panels(Mutex<HashMap<String, Panel>>);

struct Panel {
    request: Request,
    answer: Answer,
    /// Taken when Show Data First runs the query.
    show: Option<Show>,
    /// Set by Show Data First: the next Touch ID shows the data instead of allowing the query.
    stages: Option<Channel<Stage>>,
}

impl Panels {
    pub fn request(&self, label: &str) -> Option<Request> {
        self.0.lock().unwrap().get(label).map(|p| p.request.clone())
    }
}

/// Requests are asked one at a time; the others wait their turn. Touch ID answers one at a time,
/// and two panels would cover each other.
static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Ask the person at the Mac whether the query may run. `bundle`: the requester's app bundle.
pub async fn ask(app: AppHandle, request: Request, bundle: Option<String>, show: Show) -> bool {
    let _turn = TURN.lock().await;
    #[cfg(target_os = "macos")]
    if let Some(answer) = panel::ask(&app, request.clone(), bundle, show).await {
        return answer;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (&app, bundle, show);
    let Ok(exe) = std::env::current_exe() else { return false };
    let prompt = tokio::process::Command::new(exe).args([CONFIRM, &reason(&request)]).kill_on_drop(true).status();
    matches!(tokio::time::timeout(WAIT, prompt).await, Ok(Ok(status)) if status.success())
}

/// Show Data First, from the panel: the next Touch ID runs the query and shows its result on
/// `stages` instead of allowing it, and then Touch ID asks again.
pub fn show_first(app: &AppHandle, label: &str, stages: Channel<Stage>) {
    if let Some(panel) = app.state::<AppState>().panels.0.lock().unwrap().get_mut(label) {
        if panel.show.is_some() {
            panel.stages = Some(stages);
        }
    }
}

/// Answer the request of the panel `label`.
fn give_to(app: &AppHandle, label: &str, allowed: Option<bool>) {
    if let Some(panel) = app.state::<AppState>().panels.0.lock().unwrap().get(label) {
        give(&panel.answer, allowed);
    }
}

/// Deny from the panel: its button, Escape, or closing it.
pub fn deny(app: &AppHandle, label: &str) {
    #[cfg(target_os = "macos")]
    panel::deny(app, label);
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label);
}

/// Started as the system prompt for one query (see `ask`): the exit code, 0 when it was allowed.
pub fn prompt() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next()? != CONFIRM {
        return None;
    }
    Some(if confirm(&args.next().unwrap_or_default()) { 0 } else { 1 })
}

/// What the system prompt says after "1Client is trying to".
fn reason(r: &Request) -> String {
    // Characters that change how the text around them shows without showing themselves (direction
    // overrides, zero-width spaces) show by their code, so the query can't look unlike what runs.
    let flat: String = r
        .sql
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .map(|c| match c {
            '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}' => format!("<U+{:04X}>", c as u32),
            c => c.to_string(),
        })
        .collect();
    let shown = match flat.char_indices().nth(300) {
        Some((cut, _)) => format!("{}…", &flat[..cut]),
        None => flat,
    };
    let place = if r.database.is_empty() { r.connection.clone() } else { format!("{} ({})", r.connection, r.database) };
    format!("run a query on {place} from the command line: {shown}")
}

/// The system prompt: Touch ID, or the Mac password where there is none.
#[cfg(target_os = "macos")]
fn confirm(reason: &str) -> bool {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    let (tx, rx) = std::sync::mpsc::channel();
    // SAFETY: a new context, used once; the reply is called once, on a queue of the system's.
    let context = unsafe { LAContext::new() };
    let reply = RcBlock::new(move |allowed: Bool, _: *mut NSError| {
        let _ = tx.send(allowed.as_bool());
    });
    unsafe {
        context.evaluatePolicy_localizedReason_reply(
            LAPolicy::DeviceOwnerAuthentication,
            &NSString::from_str(reason),
            &reply,
        )
    };
    rx.recv().unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
fn confirm(_reason: &str) -> bool {
    false
}

/// The app the command with process id `pid` runs in, and its bundle path: (None, None) when unknown.
pub fn requester(pid: Option<i32>) -> (Option<String>, Option<String>) {
    #[cfg(target_os = "macos")]
    return pid.and_then(app_of).unzip();
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        (None, None)
    }
}

/// The app a process runs in: the outermost `.app` bundle up its process tree, skipping 1Client's
/// own executable (which the `1client` command is). Returns its name and bundle path.
#[cfg(target_os = "macos")]
fn app_of(mut pid: i32) -> Option<(String, String)> {
    let own = std::env::current_exe().ok().map(|p| p.display().to_string());
    for _ in 0..64 {
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer is as long as we say.
        let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if n > 0 {
            let path = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
            if Some(&path) != own.as_ref() {
                if let Some(end) = path.find(".app/") {
                    let bundle = &path[..end + 4];
                    let name = bundle.rsplit('/').next()?.trim_end_matches(".app").to_string();
                    return Some((name, bundle.to_string()));
                }
            }
        }
        // SAFETY: a plain C struct, zeroed and filled in by the call.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        let got = unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
        };
        if got != size || info.pbi_ppid <= 1 {
            return None;
        }
        pid = info.pbi_ppid as i32;
    }
    None
}

#[cfg(target_os = "macos")]
mod panel {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::Bool;
    use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationOptions, NSAutoresizingMaskOptions, NSBitmapImageFileType,
        NSBitmapImageRep, NSRunningApplication, NSWindow, NSWindowButton, NSWorkspace,
    };
    use objc2_foundation::{NSDictionary, NSError, NSPoint, NSRect, NSSize, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use objc2_local_authentication_embedded_ui::LAAuthenticationView;
    use tauri::{AppHandle, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
    use tokio::sync::oneshot;

    use super::{give, give_to, Answer, Panel, Request, Show, Stage, WAIT};
    use crate::AppState;

    /// The panel's size; the Touch ID view sits in its bottom right corner (see `.approve-touch`).
    const WIDTH: f64 = 460.0;
    const HEIGHT: f64 = 520.0;
    /// Its size once it shows the data, which leaves room for the rows.
    const DATA_WIDTH: f64 = 780.0;
    const DATA_HEIGHT: f64 = 640.0;
    const TOUCH: f64 = 34.0;
    const MARGIN: f64 = 22.0;

    /// A panel's Touch ID: what asks, and its view.
    type Touch = (Retained<LAContext>, Retained<LAAuthenticationView>);

    thread_local! {
        /// Touch ID of open panels, by window label (main thread only).
        static CONTEXTS: RefCell<HashMap<String, Touch>> = RefCell::new(HashMap::new());
    }

    /// Show the panel and wait for Touch ID or Deny. `None` when the panel can't take Touch ID: the
    /// Mac has none at hand (no sensor, or the lid is closed), 1Client could not come to the front,
    /// or Touch ID couldn't ask.
    pub async fn ask(app: &AppHandle, mut request: Request, bundle: Option<String>, show: Show) -> Option<bool> {
        // The app in front, which gets the front back afterwards, and whether Touch ID can be used.
        let (front, touch_id) = on_main(app, || {
            let front = NSWorkspace::sharedWorkspace().frontmostApplication().map(|a| a.processIdentifier());
            // SAFETY: a new context, asked one question on the main thread.
            let touch_id = unsafe {
                LAContext::new().canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthenticationWithBiometrics).is_ok()
            };
            (front, touch_id)
        })
        .await?;
        if !touch_id {
            return None;
        }
        if let Some(bundle) = bundle {
            request.requester_icon = on_main(app, move || icon(&bundle)).await.flatten();
        }

        let label = format!("approve-{}", uuid::Uuid::new_v4().simple());
        let (tx, mut rx) = oneshot::channel();
        let answer: Answer = Arc::new(Mutex::new(Some(tx)));
        let panel = Panel { request, answer, show: Some(show), stages: None };
        app.state::<AppState>().panels.0.lock().unwrap().insert(label.clone(), panel);
        let main_visible = app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(false));
        let _open = Open { app: app.clone(), label: label.clone(), front, main_visible };

        let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
            .title("1Client")
            .inner_size(WIDTH, HEIGHT)
            .resizable(false)
            .minimizable(false)
            .maximizable(false)
            .always_on_top(true)
            .visible_on_all_workspaces(true)
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true)
            .center()
            .build()
            .ok()?;
        let closing = (app.clone(), label.clone());
        window.on_window_event(move |event| {
            if let WindowEvent::Destroyed = event {
                deny(&closing.0, &closing.1);
            }
        });
        let _ = window.set_focus();
        let ns = window.ns_window().ok()? as usize;

        // macOS decides whether an app may come to the front; give it a moment.
        let mut active = false;
        for _ in 0..20 {
            tokio::select! {
                answered = &mut rx => return answered.unwrap_or(Some(false)),
                () = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
            let is_active = || MainThreadMarker::new().is_some_and(|m| NSApplication::sharedApplication(m).isActive());
            active = on_main(app, is_active).await.unwrap_or(false);
            if active {
                break;
            }
        }
        if !active {
            tracing::info!("1Client could not come to the front; asking with the system prompt");
            return None;
        }

        let _ = app.run_on_main_thread(move || {
            // SAFETY: the window is this app's and stays open while the panel does; AppKit is used
            // on the main thread.
            let window = unsafe { &*(ns as *const NSWindow) };
            for kind in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
                if let Some(button) = window.standardWindowButton(kind) {
                    button.setHidden(true);
                }
            }
        });
        arm(app, &label, "allow a query from the command line");
        match tokio::time::timeout(WAIT, rx).await {
            Ok(Ok(answer)) => answer,
            _ => Some(false),
        }
    }

    /// Put a Touch ID view in the panel's bottom right corner, in place of one there, and wait for
    /// a finger: a yes goes to `touched`.
    fn arm(app: &AppHandle, label: &str, reason: &'static str) {
        let (app, label) = (app.clone(), label.to_string());
        let _ = app.clone().run_on_main_thread(move || {
            let Some(mtm) = MainThreadMarker::new() else { return };
            // The panel may have closed since.
            if !app.state::<AppState>().panels.0.lock().unwrap().contains_key(&label) {
                return;
            }
            let Some(ns) = app.get_webview_window(&label).and_then(|w| w.ns_window().ok()) else { return };
            // SAFETY: the window is open, and can close only on this thread; every AppKit object is
            // used on the main thread.
            unsafe {
                let window = &*(ns as *const NSWindow);
                let context = LAContext::new();
                let view = LAAuthenticationView::initWithContext(LAAuthenticationView::alloc(mtm), &context);
                if let Some(content) = window.contentView() {
                    let size = content.frame().size;
                    let flipped = content.isFlipped();
                    let y = if flipped { size.height - MARGIN - TOUCH } else { MARGIN };
                    view.setFrame(NSRect::new(NSPoint::new(size.width - MARGIN - TOUCH, y), NSSize::new(TOUCH, TOUCH)));
                    // It stays in the corner when the panel grows.
                    let top = if flipped {
                        NSAutoresizingMaskOptions::ViewMinYMargin
                    } else {
                        NSAutoresizingMaskOptions::ViewMaxYMargin
                    };
                    view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin | top);
                    content.addSubview(&view);
                }
                let (app, key) = (app.clone(), label.clone());
                let reply = RcBlock::new(move |allowed: Bool, error: *mut NSError| {
                    match decided(allowed.as_bool(), error.as_ref().map(|e| e.code())) {
                        Some(true) => touched(&app, &key),
                        other => give_to(&app, &key, other),
                    }
                });
                context.evaluatePolicy_localizedReason_reply(
                    LAPolicy::DeviceOwnerAuthentication,
                    &NSString::from_str(reason),
                    &reply,
                );
                if let Some((_, old)) = CONTEXTS.with(|c| c.borrow_mut().insert(label, (context, view))) {
                    old.removeFromSuperview();
                }
            }
        });
    }

    /// Touch ID said yes: the query may run. After Show Data First it runs now instead, the panel
    /// shows its result, and Touch ID asks again.
    fn touched(app: &AppHandle, label: &str) {
        let state = app.state::<AppState>();
        let mut panels = state.panels.0.lock().unwrap();
        let Some(panel) = panels.get_mut(label) else { return };
        // Not asked to show the data first, or already shown.
        let Some(stages) = panel.stages.clone() else { return give(&panel.answer, Some(true)) };
        let Some(show) = panel.show.take() else { return give(&panel.answer, Some(true)) };
        drop(panels);
        let (tx, rx) = oneshot::channel();
        if show.try_send(tx).is_err() {
            return;
        }
        let _ = stages.send(Stage::Running);
        let key = label.to_string();
        // While it runs there is nothing to touch.
        let _ = app.run_on_main_thread(move || {
            if let Some((_, view)) = CONTEXTS.with(|c| c.borrow_mut().remove(&key)) {
                view.removeFromSuperview();
            }
        });
        let (app, label) = (app.clone(), label.to_string());
        tauri::async_runtime::spawn(async move {
            // No result: the command went away, and the panel with it.
            let Ok(result) = rx.await else { return };
            let (output, error) = match result {
                Ok(output) => (Some(output), None),
                Err(e) => (None, Some(e)),
            };
            // Room for the rows; an error fits as it is.
            if let Some(window) = app.get_webview_window(&label).filter(|_| output.is_some()) {
                let _ = window.set_resizable(true);
                let _ = window.set_min_size(Some(LogicalSize::new(WIDTH, HEIGHT)));
                let _ = window.set_size(LogicalSize::new(DATA_WIDTH, DATA_HEIGHT));
                let _ = window.center();
            }
            let _ = stages.send(Stage::Shown { output, error });
            // A finger still on the sensor is not a second yes.
            tokio::time::sleep(Duration::from_millis(700)).await;
            arm(&app, &label, "send a query's result to the command line");
        });
    }

    /// Touch ID's answer: yes, no (the person cancelled or Denied, or the finger didn't match), or
    /// `None` when it couldn't ask (macOS cancelled it, Touch ID is locked after failed tries, …).
    pub(super) fn decided(allowed: bool, error: Option<isize>) -> Option<bool> {
        // LAError: authenticationFailed -1, userCancel -2, appCancel -9 (Deny).
        match (allowed, error) {
            (true, _) => Some(true),
            (false, Some(-1 | -2 | -9)) => Some(false),
            (false, _) => None,
        }
    }

    /// Deny: answer no, and stop waiting for Touch ID.
    pub fn deny(app: &AppHandle, label: &str) {
        give_to(app, label, Some(false));
        let label = label.to_string();
        let _ = app.run_on_main_thread(move || {
            if let Some((context, _)) = CONTEXTS.with(|c| c.borrow_mut().remove(&label)) {
                // SAFETY: the context is used on the main thread.
                unsafe { context.invalidate() };
            }
        });
    }

    /// Closes the panel however the request ends, and gives the front back to the app that had it.
    struct Open {
        app: AppHandle,
        label: String,
        /// Process id of the app in front before the panel.
        front: Option<i32>,
        main_visible: bool,
    }

    impl Drop for Open {
        fn drop(&mut self) {
            deny(&self.app, &self.label);
            self.app.state::<AppState>().panels.0.lock().unwrap().remove(&self.label);
            if let Some(w) = self.app.get_webview_window(&self.label) {
                let _ = w.destroy();
            }
            let (front, main_visible, app) = (self.front, self.main_visible, self.app.clone());
            let _ = self.app.run_on_main_thread(move || {
                let back = front
                    .filter(|&pid| pid != std::process::id() as i32)
                    .and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
                    .is_some_and(|a| a.activateWithOptions(NSApplicationActivationOptions::empty()));
                if !back && !main_visible {
                    let _ = app.hide();
                }
            });
        }
    }

    /// Run `f` on the main thread and wait for its result.
    async fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (tx, rx) = oneshot::channel();
        app.run_on_main_thread(move || {
            let _ = tx.send(f());
        })
        .ok()?;
        rx.await.ok()
    }

    /// An app's icon as a PNG data URL, 128 pixels square.
    fn icon(bundle: &str) -> Option<String> {
        MainThreadMarker::new()?;
        let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(bundle));
        let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(128.0, 128.0));
        // SAFETY: plain AppKit calls on an image of our own.
        let cg = unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
        let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
        Some(format!("data:image/png;base64,{}", data_encoding::BASE64.encode(&png.to_vec())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_prompt_names_the_place_and_shows_the_query() {
        let r = Request {
            connection: "test-crm".into(),
            database: "crm".into(),
            sql: "SELECT *\n  FROM deals\n LIMIT 5;".into(),
            ..Default::default()
        };
        assert_eq!(reason(&r), "run a query on test-crm (crm) from the command line: SELECT * FROM deals LIMIT 5;");
        let long =
            Request { connection: "prod".into(), sql: format!("SELECT {}", "x, ".repeat(200)), ..Default::default() };
        assert!(reason(&long).ends_with('…'));
        assert!(reason(&long).starts_with("run a query on prod from the command line: SELECT x,"));
        let disguised =
            Request { connection: "prod".into(), sql: "SELECT 1 -- \u{202e};2 TCELES".into(), ..Default::default() };
        assert!(reason(&disguised).ends_with("SELECT 1 -- <U+202E>;2 TCELES"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_the_person_says_no_in_the_panel() {
        assert_eq!(panel::decided(true, None), Some(true));
        // Cancelled, Denied, or a finger that didn't match.
        for code in [-2, -9, -1] {
            assert_eq!(panel::decided(false, Some(code)), Some(false));
        }
        // macOS cancelled it, or Touch ID is locked: the system prompt asks instead.
        for code in [-4, -8, -1004] {
            assert_eq!(panel::decided(false, Some(code)), None);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_app_a_process_runs_in() {
        // The test runs inside some app (a terminal, an editor) or none, never in 1Client's bundle.
        if let Some((name, bundle)) = app_of(std::process::id() as i32) {
            assert!(bundle.ends_with(&format!("{name}.app")), "{name} {bundle}");
        }
        assert_eq!(app_of(i32::MAX), None);
    }
}
