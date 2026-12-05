//! The `1client` command.

use std::io::IsTerminal;
use std::path::Path;
use std::time::Duration;

use rustyline::error::ReadlineError;
use rustyline::DefaultEditor;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use super::{socket_path, Listed, Reply, Request, APP_ID};

/// The whole manual: short enough to hand to an AI agent as is.
const USAGE: &str = r#"1client runs SQL on the databases saved in 1Client and prints JSON. 1Client keeps the
passwords, SSH tunnels and approvals, so this command never needs them. It can use only the
connections opened to the command line in 1Client.

Commands (each prints JSON):
  1client list                       the connections you can use: name, engine, environment,
                                     database (the default one), ask (true: queries need approval)
  1client databases <connection>     the databases on that connection's server
  1client tables <target>            the tables and views, each with its columns: name, type,
                                     nullable, and primaryKey or references where they apply
  1client query <target> "<sql>"     run SQL; with no "<sql>", it is read from stdin
  1client                            for people: pick a connection and a database, then type SQL

<target> is a connection name, or <connection>/<database> for another database on its server.

A statement that returns rows gives an array of objects keyed by column name; any other gives
{"rowCount": n}; several statements give an array with one result each. Numbers, booleans and
JSON keep their type, decimals are strings. At most 10000 rows come back (a note on stderr says
so), so use LIMIT.

On a connection with "ask": true, each query waits until the person at the Mac confirms it with
Touch ID or their password, maybe after looking at its rows. If they decline, you get no result
and nothing is changed.

Exit codes: 0 done, 1 failed (the reason is on stderr), 2 wrong usage.

Examples:
  1client list
  1client tables shop
  1client query shop "SELECT id, email FROM customers ORDER BY id LIMIT 5"
  1client query shop/warehouse "SELECT count(*) FROM stock_items""#;

enum Failure {
    Usage(String),
    Error(String),
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure::Error(e.to_string())
    }
}

/// Run the command; the process exit code.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    match runtime.block_on(run(&args, &socket_path())) {
        Ok(Some(output)) => {
            println!("{output}");
            0
        }
        Ok(None) => 0,
        Err(Failure::Usage(message)) => {
            eprintln!("1client: {message} `1client help` explains how to use it.");
            2
        }
        Err(Failure::Error(message)) => {
            eprintln!("1client: {message}");
            1
        }
    }
}

/// What to print, for the commands that print one thing.
async fn run(args: &[String], socket: &Path) -> Result<Option<String>, Failure> {
    let usage = |m: &str| Failure::Usage(m.into());
    match args.first().map(String::as_str) {
        None => interactive(socket).await.map(|()| None),
        Some("help" | "-h" | "--help") => Ok(Some(USAGE.into())),
        Some("list") => Ok(Some(json(&connections(socket).await?))),
        Some("databases") => {
            let connection = args.get(1).ok_or_else(|| usage("Which connection?"))?;
            Ok(Some(json(&databases(socket, connection).await?)))
        }
        Some("tables") => {
            let target = args.get(1).ok_or_else(|| usage("Which connection?"))?;
            match request(socket, &Request::Tables { connection: target.clone() }).await? {
                Reply::Tables(tables) => Ok(Some(json(&tables))),
                other => Err(unexpected(other)),
            }
        }
        Some("query") => {
            let target = args.get(1).ok_or_else(|| usage("Which connection?"))?;
            let mut sql = args[2..].join(" ");
            if sql.trim().is_empty() && !std::io::stdin().is_terminal() {
                sql = std::io::read_to_string(std::io::stdin())?;
            }
            if sql.trim().is_empty() {
                return Err(usage("What SQL? Pass it after the connection, or pipe it in."));
            }
            Ok(Some(query(socket, target, None, sql).await?))
        }
        Some(other) => Err(usage(&format!("There is no command “{other}”."))),
    }
}

async fn connections(socket: &Path) -> Result<Vec<Listed>, Failure> {
    match request(socket, &Request::List).await? {
        Reply::Connections(list) => Ok(list),
        other => Err(unexpected(other)),
    }
}

async fn databases(socket: &Path, connection: &str) -> Result<Vec<String>, Failure> {
    match request(socket, &Request::Databases { connection: connection.into() }).await? {
        Reply::Databases(names) => Ok(names),
        other => Err(unexpected(other)),
    }
}

/// Run SQL and give the result as JSON; notes (rows left out) go to stderr.
async fn query(socket: &Path, connection: &str, database: Option<String>, sql: String) -> Result<String, Failure> {
    let asked = Request::Query { connection: connection.into(), database, sql };
    match request(socket, &asked).await? {
        Reply::Results { mut results, notes } => {
            for note in notes {
                eprintln!("{note}");
            }
            Ok(match results.len() {
                1 => json(&results.remove(0)),
                _ => json(&results),
            })
        }
        other => Err(unexpected(other)),
    }
}

/// Pick a connection and a database, then read SQL until `\q` or Ctrl-D.
async fn interactive(socket: &Path) -> Result<(), Failure> {
    let list = connections(socket).await?;
    if list.is_empty() {
        return Err(Failure::Error(
            "No connection is open to the command line yet. In 1Client, edit a connection and set Command line to Allowed or Ask each time.".into(),
        ));
    }
    let mut editor = DefaultEditor::new().map_err(|e| Failure::Error(e.to_string()))?;

    let width = list.iter().map(|c| c.name.chars().count()).max().unwrap_or(0);
    println!("Connections open to the command line:");
    for (i, c) in list.iter().enumerate() {
        let database = if c.database.is_empty() { String::new() } else { format!(" · {}", c.database) };
        let ask = if c.ask { "   asks each time" } else { "" };
        println!("  {:>2}  {:<width$}  {} · {}{database}{ask}", i + 1, c.name, c.engine, c.environment);
    }
    let Some(picked) = choose(&mut editor, "Connection: ", list.len(), None)? else { return Ok(()) };
    let connection = &list[picked];

    let names = databases(socket, &connection.name).await?;
    let default = names.iter().position(|n| *n == connection.database);
    println!("Databases on {}:", connection.name);
    for (i, name) in names.iter().enumerate() {
        println!("  {:>2}  {name}{}", i + 1, if Some(i) == default { "   (default)" } else { "" });
    }
    let prompt = match default {
        Some(i) => format!("Database [{}]: ", i + 1),
        None => "Database: ".into(),
    };
    let Some(picked) = choose(&mut editor, &prompt, names.len(), default)? else { return Ok(()) };
    let database = names[picked].clone();

    println!("Type SQL and end it with ; to run it. \\q quits.");
    let prompt = format!("{}/{database}> ", connection.name);
    let mut buffer = String::new();
    loop {
        let line = match editor.readline(if buffer.is_empty() { prompt.as_str() } else { "   ...> " }) {
            Ok(line) => line,
            Err(ReadlineError::Interrupted) => {
                buffer.clear();
                continue;
            }
            Err(ReadlineError::Eof) => return Ok(()),
            Err(e) => return Err(Failure::Error(e.to_string())),
        };
        if buffer.is_empty() && matches!(line.trim(), "\\q" | "quit" | "exit") {
            return Ok(());
        }
        buffer.push_str(&line);
        buffer.push('\n');
        if !line.trim_end().ends_with(';') {
            continue;
        }
        let sql = std::mem::take(&mut buffer);
        let _ = editor.add_history_entry(sql.trim());
        match query(socket, &connection.name, Some(database.clone()), sql).await {
            Ok(output) => println!("{output}"),
            Err(Failure::Error(e) | Failure::Usage(e)) => eprintln!("{e}"),
        }
    }
}

/// A number from 1 to `count`, or Return for `default`. `None`: the person quit.
fn choose(
    editor: &mut DefaultEditor,
    prompt: &str,
    count: usize,
    default: Option<usize>,
) -> Result<Option<usize>, Failure> {
    loop {
        let answer = match editor.readline(prompt) {
            Ok(answer) => answer,
            Err(ReadlineError::Interrupted | ReadlineError::Eof) => return Ok(None),
            Err(e) => return Err(Failure::Error(e.to_string())),
        };
        match (answer.trim().parse::<usize>(), default) {
            (Ok(n), _) if (1..=count).contains(&n) => return Ok(Some(n - 1)),
            (Err(_), Some(d)) if answer.trim().is_empty() => return Ok(Some(d)),
            _ => eprintln!("Type a number from 1 to {count}."),
        }
    }
}

/// Send one request and wait for the answer, showing progress meanwhile. Starts the app in the
/// background when it isn't running.
async fn request(socket: &Path, request: &Request) -> Result<Reply, Failure> {
    let stream = match UnixStream::connect(socket).await {
        Ok(stream) => stream,
        Err(_) => start_app(socket).await?,
    };
    let (read, mut write) = stream.into_split();
    let mut line = serde_json::to_vec(request).map_err(|e| Failure::Error(e.to_string()))?;
    line.push(b'\n');
    write.write_all(&line).await?;

    let mut lines = BufReader::new(read).lines();
    while let Some(line) = lines.next_line().await? {
        match serde_json::from_str::<Reply>(&line).map_err(|e| Failure::Error(e.to_string()))? {
            Reply::Status(message) => {
                if std::io::stderr().is_terminal() {
                    eprintln!("{message}");
                }
            }
            Reply::Error(message) => return Err(Failure::Error(message)),
            reply => return Ok(reply),
        }
    }
    Err(Failure::Error("1Client closed the connection without answering.".into()))
}

/// Open 1Client without showing it, and wait until it listens.
async fn start_app(socket: &Path) -> Result<UnixStream, Failure> {
    if std::io::stderr().is_terminal() {
        eprintln!("Starting 1Client…");
    }
    let opened = std::process::Command::new("open")
        .args(["-g", "-b", APP_ID, "--args", "--background"])
        .stderr(std::process::Stdio::null())
        .status();
    if !opened.is_ok_and(|s| s.success()) {
        return Err(Failure::Error("1Client isn't running and could not be started. Is it in Applications?".into()));
    }
    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Ok(stream) = UnixStream::connect(socket).await {
            return Ok(stream);
        }
    }
    Err(Failure::Error("1Client was started but didn't answer. Open it once and try again.".into()))
}

fn json<T: serde::Serialize>(value: &T) -> String {
    let pretty = std::io::stdout().is_terminal();
    let text = if pretty { serde_json::to_string_pretty(value) } else { serde_json::to_string(value) };
    text.unwrap_or_default()
}

fn unexpected(reply: Reply) -> Failure {
    Failure::Error(format!("1Client gave an unexpected answer: {reply:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for the app at a new socket, answering every request with `replies`.
    async fn app(replies: Vec<Reply>) -> std::path::PathBuf {
        // Short: a socket path has to fit in 104 bytes.
        let dir = std::env::temp_dir().join(format!("oc-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("cli.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        tokio::spawn(async move {
            let replies = std::sync::Arc::new(replies);
            loop {
                let Ok((stream, _)) = listener.accept().await else { return };
                let replies = replies.clone();
                tokio::spawn(async move {
                    let (read, mut write) = stream.into_split();
                    let mut request = String::new();
                    BufReader::new(read).read_line(&mut request).await.unwrap();
                    for reply in replies.iter() {
                        crate::cli::server::send(&mut write, reply).await.unwrap();
                    }
                });
            }
        });
        socket
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn failure(r: Result<Option<String>, Failure>) -> (bool, String) {
        match r {
            Err(Failure::Usage(m)) => (true, m),
            Err(Failure::Error(m)) => (false, m),
            Ok(o) => panic!("expected a failure, got {o:?}"),
        }
    }

    #[tokio::test]
    async fn query_prints_the_result_and_skips_progress() {
        let socket = app(vec![
            Reply::Status("Connecting to shop…".into()),
            Reply::Results { results: vec![serde_json::json!([{"n": 1}])], notes: vec![] },
        ])
        .await;
        let out = run(&args(&["query", "shop", "SELECT", "1", "AS", "n"]), &socket).await.ok().flatten().unwrap();
        assert_eq!(out, r#"[{"n":1}]"#);

        let socket = app(vec![Reply::Results {
            results: vec![serde_json::json!([{"n": 1}]), serde_json::json!({"rowCount": 2})],
            notes: vec![],
        }])
        .await;
        let out = run(&args(&["query", "shop/other", "SELECT 1; UPDATE t SET x = 1"]), &socket).await;
        assert_eq!(out.ok().flatten().unwrap(), r#"[[{"n":1}],{"rowCount":2}]"#);
    }

    #[tokio::test]
    async fn errors_from_the_app_and_usage_mistakes() {
        let socket = app(vec![Reply::Error("Not approved, so the query did not run.".into())]).await;
        assert_eq!(
            failure(run(&args(&["query", "prod", "SELECT 1"]), &socket).await),
            (false, "Not approved, so the query did not run.".into())
        );

        let (usage, _) = failure(run(&args(&["query"]), &socket).await);
        assert!(usage);
        let (usage, m) = failure(run(&args(&["frobnicate"]), &socket).await);
        assert!(usage && m.contains("frobnicate"));
        assert!(run(&args(&["help"]), &socket).await.ok().flatten().unwrap().contains("1client query"));
    }

    #[tokio::test]
    async fn list_and_databases() {
        let shop = Listed {
            name: "shop".into(),
            engine: "PostgreSQL".into(),
            environment: "Local".into(),
            database: "shop".into(),
            ask: false,
        };
        let socket = app(vec![Reply::Connections(vec![shop])]).await;
        let out = run(&args(&["list"]), &socket).await.ok().flatten().unwrap();
        assert_eq!(
            out,
            r#"[{"name":"shop","engine":"PostgreSQL","environment":"Local","database":"shop","ask":false}]"#
        );

        let socket = app(vec![Reply::Databases(vec!["a".into(), "b".into()])]).await;
        assert_eq!(run(&args(&["databases", "shop"]), &socket).await.ok().flatten().unwrap(), r#"["a","b"]"#);
    }

    #[tokio::test]
    async fn tables() {
        let table = serde_json::json!({ "table": "public.orders", "columns": [{ "name": "id", "type": "bigint", "nullable": false, "primaryKey": true }] });
        let socket = app(vec![Reply::Tables(vec![table])]).await;
        assert_eq!(
            run(&args(&["tables", "shop"]), &socket).await.ok().flatten().unwrap(),
            r#"[{"table":"public.orders","columns":[{"name":"id","type":"bigint","nullable":false,"primaryKey":true}]}]"#
        );
        let (usage, _) = failure(run(&args(&["tables"]), &socket).await);
        assert!(usage);
    }
}
