//! The app's side of the `1client` command: a socket in the app's data folder that only this user
//! can open. Each connection to it carries one request and gets one answer.

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oneclient_core::{CliAccess, ConnectionProfile, Engine, HistoryEntry, QueryOutput, ResultSet, Session, TableInfo};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, Mutex};
use uuid::Uuid;

use super::{approve, socket_path, Listed, Reply, Request};
use crate::AppState;

/// Sessions nobody used for this long are closed, and their SSH tunnels with them.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// Longest request read, SQL included.
const MAX_REQUEST: u64 = 16 * 1024 * 1024;

/// Asks the person at the Mac whether a query may run; the second value is the bundle path of the
/// app the command runs in, for its icon, and the third runs the query for Show Data First.
pub type Approve =
    dyn Fn(approve::Request, Option<String>, approve::Show) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync;

/// Sessions the command line opened, by connection and database, reused while in use.
#[derive(Default)]
pub struct CliSessions(Mutex<HashMap<(Uuid, String), Cached>>);

struct Cached {
    /// The settings it was opened with: an edited connection gets a new session.
    profile: ConnectionProfile,
    session: Arc<Session>,
    used: Instant,
}

impl CliSessions {
    async fn prune(&self) {
        self.0.lock().await.retain(|_, c| c.used.elapsed() < IDLE);
    }
}

/// Listen for the `1client` command for as long as the app runs.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let listener = match bind(&socket_path()) {
            Ok(listener) => listener,
            Err(e) => return tracing::warn!("the 1client command can't reach the app: {e}"),
        };
        let pruning = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                pruning.state::<AppState>().cli.prune().await;
            }
        });
        let asking = app.clone();
        let approve: Arc<Approve> =
            Arc::new(move |request, bundle, show| Box::pin(approve::ask(asking.clone(), request, bundle, show)));
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let (app, approve) = (app.clone(), approve.clone());
                    tauri::async_runtime::spawn(async move {
                        serve(stream, &app.state::<AppState>(), approve.as_ref()).await;
                    });
                }
                Err(e) => {
                    tracing::warn!("1client: {e}");
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
    });
}

/// A socket only this user can open. A file left by an app that quit is replaced.
fn bind(path: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Read one request, answer it, close. When the command goes away first (Ctrl-C), the work stops
/// there, and an approval it was waiting for is withdrawn.
pub(crate) async fn serve(stream: UnixStream, state: &AppState, approve: &Approve) {
    let peer = stream.peer_cred().ok().and_then(|c| c.pid());
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read.take(MAX_REQUEST));
    let mut line = String::new();
    let reply = match read.read_line(&mut line).await {
        Ok(_) => match serde_json::from_str::<Request>(&line) {
            Ok(request) => tokio::select! {
                reply = handle(state, request, approve, peer, &mut write) => reply.unwrap_or_else(Reply::Error),
                () = gone(&mut read) => return,
            },
            Err(e) => Reply::Error(format!("1Client didn't understand the request: {e}")),
        },
        Err(e) => Reply::Error(e.to_string()),
    };
    let _ = send(&mut write, &reply).await;
}

/// Returns when the command has closed its end.
async fn gone(read: &mut (impl AsyncReadExt + Unpin)) {
    let mut byte = [0u8; 1];
    while let Ok(1..) = read.read(&mut byte).await {}
}

pub(crate) async fn send(out: &mut (impl AsyncWrite + Unpin), reply: &Reply) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(reply).map_err(std::io::Error::other)?;
    line.push(b'\n');
    out.write_all(&line).await
}

/// `peer`: the process id of the command, to name the app it runs in.
async fn handle(
    state: &AppState,
    request: Request,
    approve: &Approve,
    peer: Option<i32>,
    out: &mut (impl AsyncWrite + Unpin),
) -> Result<Reply, String> {
    match request {
        Request::List => Ok(Reply::Connections(listed(state).await)),
        Request::Databases { connection } => {
            let (profile, database) = find(state, &connection).await?;
            let session = session(state, &profile, database, out).await?;
            Ok(Reply::Databases(session.databases().await.map_err(|e| e.to_string())?))
        }
        Request::Tables { connection } => {
            let (profile, database) = find(state, &connection).await?;
            let session = session(state, &profile, database, out).await?;
            let tables = session.introspect().await.map_err(|e| e.to_string())?;
            // MySQL lists every database it can see; keep the one asked for, as the sidebar does.
            let only = session.info().database;
            let shown =
                tables.iter().filter(|t| profile.engine != Engine::Mysql || only.is_empty() || t.schema == only);
            Ok(Reply::Tables(shown.map(table_json).collect()))
        }
        Request::Query { connection, database, sql } => {
            let (profile, named) = find(state, &connection).await?;
            let database = database.or(named);
            // The result Show Data First showed in the panel: allowed, the command gets this one.
            let mut shown = None;
            if profile.cli == CliAccess::Ask {
                let _ = send(out, &Reply::Status("Waiting for your approval in 1Client…".into())).await;
                let (requester, bundle) = approve::requester(peer);
                let request = approve::Request {
                    connection: profile.name.clone(),
                    database: database.clone().unwrap_or_else(|| profile.database.clone()),
                    engine: oneclient_core::steps::engine_name(profile.engine).into(),
                    environment: environment_name(state, &profile.environment).await,
                    sql: sql.clone(),
                    requester,
                    requester_icon: None,
                };
                let (show, mut asked) = mpsc::channel(1);
                let mut approval = approve(request, bundle, show);
                // Show Data First runs the query while the panel stays open, so Deny still works.
                let mut running = std::pin::pin!(None);
                let mut reply = None;
                loop {
                    tokio::select! {
                        allowed = &mut approval => {
                            if allowed {
                                break;
                            }
                            return Err(match shown {
                                Some(_) => "Not approved, so the result was not sent.".into(),
                                None => "Not approved, so the query did not run.".into(),
                            });
                        }
                        Some(to) = asked.recv(), if reply.is_none() && shown.is_none() => {
                            let (profile, database, sql) = (&profile, database.clone(), &sql);
                            // The panel shows its progress; the command keeps waiting for approval.
                            let quiet = async move { run(state, profile, database, sql, &mut tokio::io::sink()).await };
                            running.set(Some(quiet));
                            reply = Some(to);
                        }
                        result = async { running.as_mut().as_pin_mut().unwrap().await }, if reply.is_some() => {
                            running.set(None);
                            if let Some(to) = reply.take() {
                                let _ = to.send(result.clone());
                            }
                            shown = Some(result);
                        }
                    }
                }
                if let Some(rest) = running.as_mut().as_pin_mut() {
                    shown = Some(rest.await);
                }
            }
            let output = match shown {
                Some(result) => result,
                None => run(state, &profile, database, &sql, out).await,
            }?;
            let notes = output
                .sets
                .iter()
                .filter(|s| s.truncated)
                .map(|s| match s.row_count {
                    Some(total) => format!("Only the first {} of {total} rows are included.", s.rows.len()),
                    None => format!("Only the first {} rows are included.", s.rows.len()),
                })
                .collect();
            Ok(Reply::Results { results: output.sets.iter().map(ResultSet::to_json).collect(), notes })
        }
    }
}

/// Run SQL in the command line's session, and keep it in the connection's history, marked as run
/// from the command line.
async fn run(
    state: &AppState,
    profile: &ConnectionProfile,
    database: Option<String>,
    sql: &str,
    out: &mut (impl AsyncWrite + Unpin),
) -> Result<QueryOutput, String> {
    let session = session(state, profile, database, out).await?;
    let started = Instant::now();
    let result = session.run(sql, false).await;
    let mut entry = HistoryEntry::of_run(profile.id, sql, started.elapsed().as_millis() as u64, &result);
    entry.from_cli = true;
    if let Err(e) = state.queries.lock().await.record(entry) {
        tracing::warn!("query history not saved: {e}");
    }
    result.map_err(|e| e.to_string())
}

/// An environment's display name ("Production" for `production`).
async fn environment_name(state: &AppState, id: &str) -> String {
    let environments = state.environments.lock().await;
    environments.list().iter().find(|e| e.id == id).map_or(id.to_string(), |e| e.name.clone())
}

/// The connections open to the command line, with their environment's name.
async fn listed(state: &AppState) -> Vec<Listed> {
    let environments = state.environments.lock().await;
    let env_name =
        |id: &str| environments.list().iter().find(|e| e.id == id).map_or(id.to_string(), |e| e.name.clone());
    state
        .store
        .lock()
        .await
        .list()
        .iter()
        .filter(|p| p.cli != CliAccess::Off)
        .map(|p| Listed {
            name: p.name.clone(),
            engine: oneclient_core::steps::engine_name(p.engine).into(),
            environment: env_name(&p.environment),
            database: p.database.clone(),
            ask: p.cli == CliAccess::Ask,
        })
        .collect()
}

/// A table for the command line: `{"table": "schema.name", "columns": [...]}`, with `"view": true`
/// for views, and per column its name, type, whether it takes NULL, and only where they apply
/// `"primaryKey": true` and the `"references"` of a foreign key.
fn table_json(t: &TableInfo) -> serde_json::Value {
    let columns: Vec<_> = t
        .columns
        .iter()
        .map(|c| {
            let mut column = serde_json::json!({ "name": c.name, "type": c.data_type, "nullable": c.nullable });
            if c.primary_key {
                column["primaryKey"] = true.into();
            }
            if let Some(target) = &c.references {
                column["references"] = target.clone().into();
            }
            column
        })
        .collect();
    let mut table = serde_json::json!({ "table": format!("{}.{}", t.schema, t.name), "columns": columns });
    if t.kind == "view" {
        table["view"] = true.into();
    }
    table
}

/// A saved connection by name (any case) or id, if it is open to the command line, and the database
/// named after a slash (`shop/warehouse`), if any.
async fn find(state: &AppState, target: &str) -> Result<(ConnectionProfile, Option<String>), String> {
    let store = state.store.lock().await;
    let named =
        |name: &str| store.list().iter().find(|p| p.name.eq_ignore_ascii_case(name) || p.id.to_string() == name);
    // A name with a slash in it is still a name.
    let (found, name, database) = match (named(target), target.split_once('/')) {
        (Some(p), _) => (Some(p), target, None),
        (None, Some((name, database))) => (named(name), name, Some(database.to_string())),
        (None, None) => (None, target, None),
    };
    match found {
        None => Err(format!("There is no connection named “{name}”. `1client list` shows the ones you can use.")),
        Some(p) if p.cli == CliAccess::Off => Err(format!(
            "“{}” is closed to the command line. To open it, edit the connection in 1Client and set Command line to Allowed or Ask each time.",
            p.name
        )),
        Some(p) => Ok((p.clone(), database)),
    }
}

/// The command line's session for a connection and database: the open one, or a new one.
async fn session(
    state: &AppState,
    profile: &ConnectionProfile,
    database: Option<String>,
    out: &mut (impl AsyncWrite + Unpin),
) -> Result<Arc<Session>, String> {
    let database = database.unwrap_or_else(|| profile.database.clone());
    let key = (profile.id, database.clone());
    // Opening the connection in the app only touches its last-used time; that needs no new session.
    let settings = |p: &ConnectionProfile| ConnectionProfile { last_used_at: None, ..p.clone() };
    if let Some(cached) = state.cli.0.lock().await.get_mut(&key) {
        if settings(&cached.profile) == settings(profile) {
            cached.used = Instant::now();
            return Ok(cached.session.clone());
        }
    }
    let _ = send(out, &Reply::Status(format!("Connecting to {}…", profile.name))).await;
    let secrets = state.secrets.load(profile).await.map_err(|e| e.to_string())?;
    let target = ConnectionProfile { database, ..profile.clone() };
    let session = Arc::new(Session::open(target, &secrets).await.map_err(|e| e.to_string())?);
    let cached = Cached { profile: profile.clone(), session: session.clone(), used: Instant::now() };
    state.cli.0.lock().await.insert(key, cached);
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oneclient_core::{Engine, Network, SslMode};

    fn temp_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oneclient-cli-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn profile(name: &str, cli: CliAccess) -> ConnectionProfile {
        ConnectionProfile {
            id: Uuid::new_v4(),
            name: name.into(),
            engine: Engine::Postgres,
            environment: "production".into(),
            host: "127.0.0.1".into(),
            port: 1,
            user: "app".into(),
            database: "shop".into(),
            ssl_mode: SslMode::Disable,
            network: Network::default(),
            confirm_writes: true,
            read_only: false,
            cli,
            last_used_at: None,
        }
    }

    fn yes(_: approve::Request, _: Option<String>, _: approve::Show) -> Pin<Box<dyn Future<Output = bool> + Send>> {
        Box::pin(async { true })
    }
    fn no(_: approve::Request, _: Option<String>, _: approve::Show) -> Pin<Box<dyn Future<Output = bool> + Send>> {
        Box::pin(async { false })
    }

    type Seen = Arc<std::sync::Mutex<Option<Result<QueryOutput, String>>>>;

    /// Show Data First, then `allowed`; `seen` gets what the panel showed.
    fn shown_first(
        allowed: bool,
        seen: Seen,
    ) -> impl Fn(approve::Request, Option<String>, approve::Show) -> Pin<Box<dyn Future<Output = bool> + Send>> {
        move |_, _, show| {
            let seen = seen.clone();
            Box::pin(async move {
                let (tx, rx) = tokio::sync::oneshot::channel();
                show.send(tx).await.unwrap();
                *seen.lock().unwrap() = Some(rx.await.unwrap());
                allowed
            })
        }
    }

    fn connecting(replies: &[Reply]) -> usize {
        replies.iter().filter(|r| matches!(r, Reply::Status(s) if s.starts_with("Connecting"))).count()
    }

    /// Send a request through a real socket pair and collect every line the app writes.
    async fn ask(state: &AppState, request: &str, approve: &Approve) -> Vec<Reply> {
        let (mut client, server) = UnixStream::pair().unwrap();
        client.write_all(format!("{request}\n").as_bytes()).await.unwrap();
        serve(server, state, approve).await;
        let mut text = String::new();
        client.read_to_string(&mut text).await.unwrap();
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn error(replies: &[Reply]) -> &str {
        match replies.last() {
            Some(Reply::Error(e)) => e,
            other => panic!("expected an error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn only_connections_opened_to_the_command_line_are_listed_or_used() {
        let dir = temp_dir();
        let state = AppState::open(&dir).unwrap();
        for p in
            [profile("shop", CliAccess::Allowed), profile("payroll", CliAccess::Off), profile("prod", CliAccess::Ask)]
        {
            state.store.lock().await.upsert(p).unwrap();
        }

        let replies = ask(&state, r#"{"cmd":"list"}"#, &yes).await;
        let Some(Reply::Connections(list)) = replies.last() else { panic!("{replies:?}") };
        let names: Vec<_> = list.iter().map(|c| (c.name.as_str(), c.environment.as_str(), c.ask)).collect();
        assert_eq!(names, [("shop", "Production", false), ("prod", "Production", true)]);

        let off = ask(&state, r#"{"cmd":"query","connection":"PAYROLL","sql":"SELECT 1"}"#, &yes).await;
        assert!(error(&off).contains("closed to the command line"), "{off:?}");
        let unknown = ask(&state, r#"{"cmd":"databases","connection":"nope"}"#, &yes).await;
        assert!(error(&unknown).contains("no connection named “nope”"));
        let garbled = ask(&state, "SELECT 1", &yes).await;
        assert!(error(&garbled).contains("didn't understand"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn a_declined_query_never_connects_or_runs() {
        let dir = temp_dir();
        let state = AppState::open(&dir).unwrap();
        let p = profile("prod", CliAccess::Ask);
        state.store.lock().await.upsert(p.clone()).unwrap();

        let replies = ask(&state, r#"{"cmd":"query","connection":"prod","sql":"DELETE FROM orders"}"#, &no).await;
        assert!(matches!(&replies[0], Reply::Status(s) if s.contains("approval")), "{replies:?}");
        assert!(error(&replies).contains("Not approved"));
        assert!(state.cli.0.lock().await.is_empty(), "no session was opened");
        assert!(state.queries.lock().await.history(p.id).is_empty(), "nothing ran");
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn data_shown_first_is_what_the_command_gets() {
        let dir = temp_dir();
        let state = AppState::open(&dir).unwrap();
        state.store.lock().await.upsert(profile("prod", CliAccess::Ask)).unwrap();
        let sql = r#"{"cmd":"query","connection":"prod","sql":"SELECT 1"}"#;

        // Nothing listens on port 1, so the panel shows why it couldn't connect. Allowed, the command
        // gets that same answer without connecting again.
        let seen = Seen::default();
        let replies = ask(&state, sql, &shown_first(true, seen.clone())).await;
        let Some(Err(shown)) = seen.lock().unwrap().clone() else { panic!("nothing shown") };
        assert_eq!(error(&replies), shown);
        assert_eq!(connecting(&replies), 0, "{replies:?}");

        let denied = ask(&state, sql, &shown_first(false, Seen::default())).await;
        assert_eq!(error(&denied), "Not approved, so the result was not sent.");
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn a_command_that_goes_away_withdraws_its_request() {
        let dir = temp_dir();
        let state = AppState::open(&dir).unwrap();
        state.store.lock().await.upsert(profile("prod", CliAccess::Ask)).unwrap();
        // An approval nobody answers; dropping it means the request was withdrawn.
        let (asked, withdrawn) =
            (Arc::new(tokio::sync::Notify::new()), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        struct Withdrawn(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Withdrawn {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let (a, w) = (asked.clone(), withdrawn.clone());
        let waiting = move |_: approve::Request,
                            _: Option<String>,
                            _: approve::Show|
              -> Pin<Box<dyn Future<Output = bool> + Send>> {
            let (a, w) = (a.clone(), Withdrawn(w.clone()));
            Box::pin(async move {
                let _w = w;
                a.notify_one();
                std::future::pending::<bool>().await
            })
        };

        let (mut client, server) = UnixStream::pair().unwrap();
        client.write_all(b"{\"cmd\":\"query\",\"connection\":\"prod\",\"sql\":\"SELECT 1\"}\n").await.unwrap();
        let quit = async {
            asked.notified().await;
            drop(client);
        };
        let served =
            tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(serve(server, &state, &waiting), quit) });
        assert!(served.await.is_ok(), "serving stops when the command goes away");
        assert!(withdrawn.load(std::sync::atomic::Ordering::SeqCst));
        std::fs::remove_dir_all(dir).ok();
    }

    /// Against a real server (`ONECLIENT_TEST_PG` as in crates/core/tests/live.rs): typed JSON,
    /// another database, a reused session, an approved query, and the history entry.
    #[tokio::test]
    #[ignore]
    async fn runs_queries_on_a_real_server() {
        let Ok(v) = std::env::var("ONECLIENT_TEST_PG") else { return eprintln!("skip: ONECLIENT_TEST_PG") };
        let [host, port, user, password, db] = v.splitn(5, ':').collect::<Vec<_>>()[..] else { panic!("{v}") };
        let dir = temp_dir();
        let state = AppState::open(&dir).unwrap();
        let p = ConnectionProfile {
            host: host.into(),
            port: port.parse().unwrap(),
            user: user.into(),
            database: db.into(),
            ssl_mode: SslMode::Prefer,
            ..profile("pg", CliAccess::Ask)
        };
        state.store.lock().await.upsert(p.clone()).unwrap();
        let input = oneclient_core::SecretsInput { db_password: Some(password.into()), ..Default::default() };
        state.secrets.save(&p, &input).unwrap();

        let sql = r#"{"cmd":"query","connection":"pg","sql":"SELECT 1::int8 AS n, 2.50::numeric AS d, true AS ok, '{\"a\":1}'::jsonb AS j, NULL AS nothing"}"#;
        let replies = ask(&state, sql, &yes).await;
        let Some(Reply::Results { results, notes }) = replies.last() else { panic!("{replies:?}") };
        assert_eq!(results, &[serde_json::json!([{"n": 1, "d": "2.50", "ok": true, "j": {"a": 1}, "nothing": null}])]);
        assert!(notes.is_empty());
        assert_eq!(connecting(&replies), 1);

        // Show Data First: the command gets the very rows the panel showed; the query ran once.
        let seen = Seen::default();
        let random = r#"{"cmd":"query","connection":"pg","sql":"SELECT random() AS r"}"#;
        let Some(Reply::Results { results, .. }) = ask(&state, random, &shown_first(true, seen.clone())).await.pop()
        else {
            panic!()
        };
        let Some(Ok(output)) = seen.lock().unwrap().clone() else { panic!("nothing shown") };
        assert_eq!(results, vec![output.sets[0].to_json()]);

        // The second query reuses the session.
        let again = ask(
            &state,
            r#"{"cmd":"query","connection":"pg","sql":"SELECT 2 AS n; CREATE TEMP TABLE oc_cli (x int)"}"#,
            &yes,
        )
        .await;
        assert_eq!(connecting(&again), 0, "{again:?}");
        let Some(Reply::Results { results, .. }) = again.last() else { panic!("{again:?}") };
        assert_eq!(results, &[serde_json::json!([{"n": "2"}]), serde_json::json!({"rowCount": 0})]);

        let other = r#"{"cmd":"query","connection":"pg/postgres","sql":"SELECT current_database() AS db"}"#;
        let Some(Reply::Results { results, .. }) = ask(&state, other, &yes).await.pop() else { panic!() };
        assert_eq!(results, vec![serde_json::json!([{"db": "postgres"}])]);
        assert_eq!(state.cli.0.lock().await.len(), 2, "one session per database");

        let Some(Reply::Databases(names)) = ask(&state, r#"{"cmd":"databases","connection":"pg"}"#, &yes).await.pop()
        else {
            panic!()
        };
        assert!(names.contains(&db.to_string()) && names.contains(&"postgres".to_string()));

        // Tables with their columns, keys and references.
        let make = r#"{"cmd":"query","connection":"pg","sql":"CREATE TABLE oc_cli_t (id int PRIMARY KEY, parent int REFERENCES oc_cli_t(id))"}"#;
        ask(&state, make, &yes).await;
        let Some(Reply::Tables(tables)) = ask(&state, r#"{"cmd":"tables","connection":"pg"}"#, &yes).await.pop() else {
            panic!()
        };
        ask(&state, r#"{"cmd":"query","connection":"pg","sql":"DROP TABLE oc_cli_t"}"#, &yes).await;
        let table = tables.iter().find(|t| t["table"] == "public.oc_cli_t").expect("the new table");
        assert_eq!(
            table["columns"],
            serde_json::json!([
                { "name": "id", "type": "integer", "nullable": false, "primaryKey": true },
                { "name": "parent", "type": "integer", "nullable": true, "references": "public.oc_cli_t.id" }
            ])
        );

        let history = state.queries.lock().await.history(p.id);
        assert_eq!(history.len(), 6);
        assert!(history.iter().all(|e| e.from_cli));
        std::fs::remove_dir_all(dir).ok();
    }
}
