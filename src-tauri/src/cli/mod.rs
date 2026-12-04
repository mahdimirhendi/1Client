//! The `1client` command: run SQL on your saved connections from a terminal and get JSON back.
//!
//! The command is this same program, started through a link named `1client` (see
//! "Install Command Line Tool…"). It never sees a password: it sends each request to the running
//! app over a socket that only this user can open, and the app connects, asks for approval where
//! the connection wants it, and answers.

pub mod approve;
pub mod client;
pub mod install;
pub mod server;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The app's bundle identifier, used to start it when it isn't running.
pub const APP_ID: &str = "app.oneclient.desktop";

/// One request per connection to the socket, as a line of JSON. A `connection` is a saved
/// connection's name (any case) or id, or `name/database` for another database on its server.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum Request {
    /// The connections open to the command line.
    List,
    /// The databases on a connection's server.
    Databases { connection: String },
    /// The tables and views of a database, with their columns.
    Tables { connection: String },
    /// Run SQL, in `database` or the connection's own.
    Query { connection: String, database: Option<String>, sql: String },
}

/// The app's answer: any number of `status` lines, then one of the others.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply {
    /// Progress to show while the command waits ("Waiting for approval…").
    Status(String),
    Connections(Vec<Listed>),
    Databases(Vec<String>),
    Tables(Vec<serde_json::Value>),
    /// One JSON value per statement, and notes such as rows left out.
    Results {
        results: Vec<serde_json::Value>,
        notes: Vec<String>,
    },
    Error(String),
}

/// A connection as `1client list` shows it.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub name: String,
    pub engine: String,
    pub environment: String,
    /// The database it opens unless another one is asked for.
    pub database: String,
    /// Every query waits for Touch ID or the Mac password.
    pub ask: bool,
}

/// Started as `1client` rather than as the app.
pub fn invoked() -> bool {
    std::env::args_os().next().is_some_and(|arg| Path::new(&arg).file_name().is_some_and(|name| name == "1client"))
}

/// Where the app listens: `cli.sock` in its data folder.
pub fn socket_path() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let data = if cfg!(target_os = "macos") { home.join("Library/Application Support") } else { home.join(".config") };
    data.join(APP_ID).join("cli.sock")
}
