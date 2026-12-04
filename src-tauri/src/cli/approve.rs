//! Approval for queries from the command line, on connections set to "Ask each time": the macOS
//! prompt for Touch ID, or the Mac password where there is no Touch ID, naming the connection and
//! showing the query, like 1Password's.
//!
//! macOS shows that prompt for an app only while it is in front, and lets no app come to the front
//! by itself; a plain process can show it any time. So for each query the app runs a copy of itself
//! as a plain process (`--confirm`) that shows the prompt and exits with the answer. Ending that
//! process (the command went away) takes the prompt down.

use std::time::Duration;

/// Unanswered prompts are declined after this long.
const WAIT: Duration = Duration::from_secs(5 * 60);
const CONFIRM: &str = "--confirm";

/// Ask the person at the Mac whether `sql` may run.
pub async fn ask(connection: String, database: String, sql: String) -> bool {
    let Ok(app) = std::env::current_exe() else { return false };
    let prompt = tokio::process::Command::new(app)
        .args([CONFIRM, &reason(&connection, &database, &sql)])
        .kill_on_drop(true)
        .status();
    matches!(tokio::time::timeout(WAIT, prompt).await, Ok(Ok(status)) if status.success())
}

/// Started as the prompt for one query (see `ask`): the exit code, 0 when it was allowed.
pub fn prompt() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next()? != CONFIRM {
        return None;
    }
    Some(if confirm(&args.next().unwrap_or_default()) { 0 } else { 1 })
}

/// What the prompt says after "1Client is trying to".
fn reason(connection: &str, database: &str, sql: &str) -> String {
    let flat = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    let shown = match flat.char_indices().nth(300) {
        Some((cut, _)) => format!("{}…", &flat[..cut]),
        None => flat,
    };
    let place = if database.is_empty() { connection.to_string() } else { format!("{connection} ({database})") };
    format!("run a query on {place} from the command line: {shown}")
}

/// Touch ID, or the Mac password where there is none.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_prompt_names_the_place_and_shows_the_query() {
        assert_eq!(
            reason("test-crm", "crm", "SELECT *\n  FROM deals\n LIMIT 5;"),
            "run a query on test-crm (crm) from the command line: SELECT * FROM deals LIMIT 5;"
        );
        let long = format!("SELECT {}", "x, ".repeat(200));
        assert!(reason("prod", "", &long).ends_with('…'));
        assert!(reason("prod", "", &long).starts_with("run a query on prod from the command line: SELECT x,"));
    }
}
