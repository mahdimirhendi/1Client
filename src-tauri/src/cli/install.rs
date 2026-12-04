//! "Install Command Line Tool…": put `1client` on the PATH as a link to this app, the way
//! editors install their `code` or `subl` command.

use std::path::Path;
use std::process::Command;

use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// Where the link goes: a folder on every Mac's default PATH.
const LINK: &str = "/usr/local/bin/1client";

pub fn install(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let (kind, text) = match link() {
            Ok(()) => (
                MessageDialogKind::Info,
                "Installed. In a new Terminal window, run 1client to pick a connection and run SQL, or 1client help."
                    .to_string(),
            ),
            Err(None) => return, // Cancelled at the password prompt.
            Err(Some(e)) => (MessageDialogKind::Error, format!("1client could not be installed: {e}")),
        };
        app.dialog().message(text).kind(kind).title("Command Line Tool").show(|_| {});
    });
}

/// Link `LINK` to this app, asking for an administrator password only when the folder needs one.
/// `Err(None)`: the person cancelled.
fn link() -> Result<(), Option<String>> {
    let app = std::env::current_exe().map_err(|e| Some(e.to_string()))?;
    let path = Path::new(LINK);
    // An older link (to an earlier copy of the app) is replaced; anything else is left alone.
    match path.symlink_metadata() {
        Ok(m) if m.file_type().is_symlink() => {
            let _ = std::fs::remove_file(path);
        }
        Ok(_) => {
            return Err(Some(format!("{LINK} already exists and is not a link to 1Client. Remove it, then try again.")))
        }
        Err(_) => {}
    }
    if std::os::unix::fs::symlink(&app, path).is_ok() {
        return Ok(());
    }
    // AppleScript string: backslashes and quotes escaped; `quoted form of` quotes it for the shell.
    let target = app.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "do shell script \"mkdir -p /usr/local/bin && ln -sf \" & quoted form of \"{target}\" & \" {LINK}\" with administrator privileges"
    );
    let out = Command::new("osascript").arg("-e").arg(script).output().map_err(|e| Some(e.to_string()))?;
    match out.status.success() {
        true => Ok(()),
        false => {
            let why = String::from_utf8_lossy(&out.stderr);
            // -128 is "User canceled".
            Err((!why.contains("-128")).then(|| why.trim().to_string()))
        }
    }
}
