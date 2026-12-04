//! Approval for queries from the command line, on connections set to "Ask each time".
//!
//! macOS lets no app take the focus by itself, and its Touch ID prompt only shows for the app in
//! front. So the window comes forward above the other apps (without the focus) and shows the
//! query; clicking Allow brings 1Client to the front, and then Touch ID, or the Mac password where
//! there is no Touch ID, confirms it, like 1Password does.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::AppState;

/// Unanswered requests are declined after this long.
const WAIT: Duration = Duration::from_secs(5 * 60);

/// A query waiting for the person at the Mac, as the window shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub id: Uuid,
    pub connection: String,
    pub database: String,
    pub sql: String,
}

/// Requests waiting for an answer, by id.
#[derive(Default)]
pub struct Approvals(Mutex<HashMap<Uuid, oneshot::Sender<bool>>>);

impl Approvals {
    fn answer(&self, id: Uuid, allowed: bool) {
        if let Some(waiting) = self.0.lock().unwrap().remove(&id) {
            let _ = waiting.send(allowed);
        }
    }
}

/// Show the query and wait for Allow (confirmed with Touch ID or the password) or Deny.
pub async fn ask(app: AppHandle, connection: String, database: String, sql: String) -> bool {
    let request = Request { id: Uuid::new_v4(), connection, database, sql };
    let (tx, rx) = oneshot::channel();
    app.state::<AppState>().approvals.0.lock().unwrap().insert(request.id, tx);
    // Closes the request however this ends: answered, timed out, or the command went away.
    let _open = Open { app: app.clone(), id: request.id, was_visible: forward(&app) };
    let _ = app.emit("cli-approval", &request);
    tokio::time::timeout(WAIT, rx).await.ok().and_then(Result::ok).unwrap_or(false)
}

/// The window's answer. Allow counts once Touch ID or the password confirms it (the click has
/// brought the app to the front by then); otherwise the request stays open. Returns whether it
/// was allowed.
pub async fn answer(app: &AppHandle, id: Uuid, allow: bool) -> bool {
    let allowed = allow && confirm("allow a query from the command line").await;
    if allowed || !allow {
        app.state::<AppState>().approvals.answer(id, allowed);
    }
    allowed
}

struct Open {
    app: AppHandle,
    id: Uuid,
    was_visible: bool,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.app.state::<AppState>().approvals.answer(self.id, false);
        let _ = self.app.emit("cli-approval-closed", self.id);
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.set_always_on_top(false);
            if !self.was_visible {
                let _ = w.hide();
            }
        }
    }
}

/// Put the window above the other apps and bounce the Dock icon. Returns whether it was visible.
fn forward(app: &AppHandle) -> bool {
    let Some(w) = app.get_webview_window("main") else { return false };
    let was_visible = w.is_visible().unwrap_or(false);
    let _ = w.show();
    let _ = w.set_always_on_top(true);
    let _ = w.request_user_attention(Some(tauri::UserAttentionType::Critical));
    was_visible
}

/// Touch ID, or the Mac password where there is none. `reason` completes "1Client is trying to …".
async fn confirm(reason: &str) -> bool {
    #[cfg(target_os = "macos")]
    return mac::confirm(reason).await;
    #[cfg(not(target_os = "macos"))]
    {
        tracing::warn!("no way to confirm on this system: {reason}");
        false
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};

    pub async fn confirm(reason: &str) -> bool {
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            // SAFETY: a new context used once. The reply block holds on to it, so it stays alive
            // until the person answers, and is called once, on a queue of the system's.
            let context = unsafe { LAContext::new() };
            let held = context.clone();
            let tx = std::sync::Mutex::new(Some(tx));
            let reply = RcBlock::new(move |allowed: Bool, error: *mut NSError| {
                let _context = &held;
                // SAFETY: the system passes a valid error, or null.
                if let Some(error) = unsafe { error.as_ref() } {
                    tracing::info!("not confirmed: {} ({})", error.localizedDescription(), error.code());
                }
                if let Some(tx) = tx.lock().unwrap().take() {
                    let _ = tx.send(allowed.as_bool());
                }
            });
            unsafe {
                context.evaluatePolicy_localizedReason_reply(
                    LAPolicy::DeviceOwnerAuthentication,
                    &NSString::from_str(reason),
                    &reply,
                )
            };
        }
        rx.await.unwrap_or(false)
    }
}
