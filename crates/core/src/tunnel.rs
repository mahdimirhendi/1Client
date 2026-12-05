//! SSH tunnels, including multi-hop bastion chains.
//!
//! Hop 1 is reached over TCP. Every later hop is reached through a `direct-tcpip`
//! channel opened on the previous hop, and a fresh SSH session runs over that
//! channel (the same thing OpenSSH `ProxyJump` does). The last session forwards a
//! local port on 127.0.0.1 to the database host, so the drivers only ever see
//! `127.0.0.1:<port>`.
//!
//! Sessions through the same hosts to the same database server share one tunnel (`shared`), the
//! way OpenSSH's `ControlMaster` shares a connection: every tab, database and command-line session
//! after the first opens without signing in again, which matters most with an agent like
//! 1Password's that asks for approval and slows down apps that ask often.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

use russh::client::{self, Handle};
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

use crate::known_hosts::HostKeyStatus;
use crate::secrets::HopSecret;
use crate::steps::{label, Steps};
use crate::{Error, Result, SshAuth, SshHop};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a shared tunnel gets to answer a ping before a new one is opened instead.
const PING_TIMEOUT: Duration = Duration::from_secs(3);

/// An open tunnel. Dropping it closes the listener and every SSH session.
pub struct Tunnel {
    pub local_port: u16,
    accept_task: JoinHandle<()>,
    sessions: Vec<Arc<Handle<HostKeyCheck>>>,
}

impl Tunnel {
    /// An SSH session of the chain has ended (keepalives went unanswered, or the server closed it).
    pub fn is_closed(&self) -> bool {
        self.sessions.iter().any(|s| s.is_closed())
    }

    /// The chain still carries traffic: its last host answers a ping in time. After sleep a dead
    /// tunnel can look open until its keepalives run out, a minute or more.
    async fn answers(&self) -> bool {
        let Some(last) = self.sessions.last() else { return false };
        let pinged = tokio::time::timeout(PING_TIMEOUT, last.send_ping()).await;
        matches!(pinged, Ok(Ok(()))) && !self.is_closed()
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.accept_task.abort();
    }
}

/// Verifies server keys against `~/.ssh/known_hosts`. A server seen for the first time is
/// trusted and added, like `ssh -o StrictHostKeyChecking=accept-new`; a refused key is kept so
/// the UI can offer to replace it instead of showing a generic error.
pub struct HostKeyCheck {
    host: String,
    port: u16,
    refusal: Arc<Mutex<Option<Error>>>,
    /// Fingerprint of a new server's key that was added, for the step's report.
    learned: Arc<Mutex<Option<String>>>,
}

impl client::Handler for HostKeyCheck {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key,
            PublicKeyOrCertificate::Certificate(_) => {
                *self.refusal.lock().unwrap() = Some(Error::ssh(&self.host, "host certificates are not supported yet"));
                return Ok(false);
            }
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let refusal = match crate::known_hosts::check(&self.host, self.port, key) {
            HostKeyStatus::Trusted => return Ok(true),
            HostKeyStatus::Unknown => {
                // Like ssh, connect even when the key can't be written down.
                if let Err(e) = crate::known_hosts::learn(&self.host, self.port, key) {
                    tracing::warn!("{e}");
                }
                *self.learned.lock().unwrap() = Some(fingerprint);
                return Ok(true);
            }
            HostKeyStatus::Changed { line } => Error::HostKeyChanged {
                host: self.host.clone(),
                port: self.port,
                line,
                fingerprint,
                key: key.to_openssh().unwrap_or_default(),
            },
            HostKeyStatus::Revoked { line } => {
                Error::ssh(&self.host, format!("this host key is marked @revoked in ~/.ssh/known_hosts line {line}"))
            }
        };
        *self.refusal.lock().unwrap() = Some(refusal);
        Ok(false)
    }
}

/// Open tunnels by chain and database server (`chain_key`). A tunnel closes when the last session
/// using it does.
type Slot = Arc<tokio::sync::Mutex<Weak<Tunnel>>>;
static SHARED: LazyLock<Mutex<HashMap<String, Slot>>> = LazyLock::new(Default::default);

/// Like `open`, but reuses the open tunnel of the same chain to the same database server when it
/// still answers. Sessions opening at the same time wait for one tunnel instead of each signing in.
pub async fn shared(
    hops: &[(SshHop, HopSecret)],
    target_host: &str,
    target_port: u16,
    steps: &mut Steps,
) -> Result<Arc<Tunnel>> {
    let slot = {
        let mut all = SHARED.lock().unwrap();
        all.retain(|_, slot| slot.try_lock().map_or(true, |t| t.strong_count() > 0));
        all.entry(chain_key(hops, target_host, target_port)).or_default().clone()
    };
    let mut slot = slot.lock().await;
    if let Some(tunnel) = slot.upgrade().filter(|t| !t.is_closed()) {
        if tunnel.answers().await {
            return Ok(tunnel);
        }
        tracing::info!("an SSH tunnel stopped answering; opening a new one");
    }
    let tunnel = Arc::new(Box::pin(open(hops, target_host, target_port, steps)).await?);
    *slot = Arc::downgrade(&tunnel);
    Ok(tunnel)
}

/// What makes two tunnels the same: the hosts, users and sign-in methods, and the database server.
fn chain_key(hops: &[(SshHop, HopSecret)], target_host: &str, target_port: u16) -> String {
    let chain: Vec<_> = hops.iter().map(|(h, _)| (&h.host, h.port, &h.user, &h.auth)).collect();
    serde_json::to_string(&(chain, target_host, target_port)).unwrap_or_default()
}

fn ssh_config() -> Arc<client::Config> {
    Arc::new(client::Config {
        inactivity_timeout: None,
        keepalive_interval: Some(Duration::from_secs(30)),
        keepalive_max: 3,
        ..Default::default()
    })
}

/// Open the chain `hops` and forward a local port to `target_host:target_port`
/// as seen from the last hop. Each stage is recorded in `steps`.
pub async fn open(
    hops: &[(SshHop, HopSecret)],
    target_host: &str,
    target_port: u16,
    steps: &mut Steps,
) -> Result<Tunnel> {
    if hops.is_empty() {
        return Err(Error::Config("An SSH connection needs at least one host".into()));
    }
    let config = ssh_config();
    let mut sessions: Vec<Arc<Handle<HostKeyCheck>>> = Vec::with_capacity(hops.len());

    for (i, (hop, secret)) in hops.iter().enumerate() {
        let host = hop.host.as_str();
        let (refusal, learned) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(None)));
        let handler =
            HostKeyCheck { host: hop.host.clone(), port: hop.port, refusal: refusal.clone(), learned: learned.clone() };

        // 1. Reach the host: TCP for the first hop, a forwarded channel for later ones.
        let handle = match sessions.last() {
            None => {
                let tcp = steps
                    .run(
                        label::reach(host, hop.port),
                        timed(&format!("connecting to {host}:{}", hop.port), async {
                            TcpStream::connect((host, hop.port)).await.map_err(|e| Error::ssh(host, reach_message(&e)))
                        }),
                        |_| Some("Check the host name and port, and that your network or VPN can reach it.".into()),
                    )
                    .await?;
                tcp.set_nodelay(true).ok();
                handshake(steps, hop, &refusal, &learned, client::connect_stream(config.clone(), tcp, handler)).await?
            }
            Some(prev) => {
                let via = &hops[i - 1].0.host;
                let channel = steps
                    .run(
                        label::reach_via(host, hop.port, via),
                        timed(&format!("opening {host}:{} through {via}", hop.port), async {
                            prev.channel_open_direct_tcpip(hop.host.clone(), hop.port.into(), "127.0.0.1", 0)
                                .await
                                .map_err(|e| Error::ssh(via, format!("could not open a connection to {host}:{}: {e}", hop.port)))
                        }),
                        |_| Some(format!(
                            "{via} could not connect to {host}:{}. Use the address as seen from {via}, and check that it allows TCP forwarding (AllowTcpForwarding).",
                            hop.port
                        )),
                    )
                    .await?;
                let stream = client::connect_stream(config.clone(), channel.into_stream(), handler);
                handshake(steps, hop, &refusal, &learned, stream).await?
            }
        };

        // 3. Sign in.
        let mut handle = handle;
        steps
            .run(label::ssh_sign_in(&hop.user, host), authenticate(&mut handle, hop, secret), |_| Some(auth_hint(hop)))
            .await?;
        sessions.push(Arc::new(handle));
    }

    // 4. Make sure the last hop can actually reach the database before handing out the port.
    let last = sessions.last().cloned().expect("at least one session");
    let last_host = &hops[hops.len() - 1].0.host;
    steps
        .run(
            label::db_from(target_host, target_port, last_host),
            timed(&format!("opening {target_host}:{target_port} from {last_host}"), async {
                last.channel_open_direct_tcpip(target_host.to_string(), target_port.into(), "127.0.0.1", 0)
                    .await
                    .map(drop)
                    .map_err(|e| Error::ssh(last_host, format!("could not reach {target_host}:{target_port}: {e}")))
            }),
            |_| Some(format!(
                "{last_host} cannot reach {target_host}:{target_port}. Enter the database host as {last_host} sees it (often localhost or a private IP), and check the port."
            )),
        )
        .await?;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let local_port = listener.local_addr()?.port();
    let target_host = target_host.to_string();

    let accept_task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, peer)) = listener.accept().await else { break };
            let last = last.clone();
            let host = target_host.clone();
            tokio::spawn(async move {
                match last
                    .channel_open_direct_tcpip(
                        host.clone(),
                        target_port.into(),
                        peer.ip().to_string(),
                        peer.port().into(),
                    )
                    .await
                {
                    Ok(channel) => {
                        let mut stream = channel.into_stream();
                        let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                    }
                    Err(e) => tracing::warn!("forward to {host}:{target_port} failed: {e}"),
                }
            });
        }
    });

    Ok(Tunnel { local_port, accept_task, sessions })
}

/// 2. SSH handshake, including the host key check.
async fn handshake(
    steps: &mut Steps,
    hop: &SshHop,
    refusal: &Arc<Mutex<Option<Error>>>,
    learned: &Arc<Mutex<Option<String>>>,
    fut: impl std::future::Future<Output = Result<Handle<HostKeyCheck>, russh::Error>>,
) -> Result<Handle<HostKeyCheck>> {
    let host = hop.host.as_str();
    let handle = steps
        .run(
            label::host_key(host),
            timed(&format!("SSH handshake with {host}"), async {
                fut.await.map_err(|e| refusal.lock().unwrap().take().unwrap_or_else(|| Error::ssh(host, format!("SSH handshake failed: {e}"))))
            }),
            |e| match e {
                Error::HostKeyChanged { .. } => Some(
                    "If the server was rebuilt or reinstalled, replace the old key. If you don't know why it changed, don't connect: someone may be intercepting the connection.".into(),
                ),
                _ => Some("The server is not speaking SSH on this port, or uses algorithms 1Client does not support.".into()),
            },
        )
        .await?;
    if let Some(fingerprint) = learned.lock().unwrap().take() {
        steps.note(format!("new server, key {fingerprint} added to ~/.ssh/known_hosts"));
    }
    Ok(handle)
}

async fn timed<T>(what: &str, fut: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(CONNECT_TIMEOUT, fut)
        .await
        .unwrap_or_else(|_| Err(Error::Timeout(format!("{what} took longer than {}s", CONNECT_TIMEOUT.as_secs()))))
}

pub(crate) fn reach_message(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::ConnectionRefused => "connection refused (nothing is listening on that port)".into(),
        _ if e.to_string().contains("failed to lookup") || e.to_string().contains("nodename nor servname") => {
            "host name not found".into()
        }
        _ => e.to_string(),
    }
}

fn auth_hint(hop: &SshHop) -> String {
    match &hop.auth {
        SshAuth::Agent { .. } => {
            "Check that the agent has the right key loaded (`ssh-add -l`) and that it is in the server's authorized_keys."
                .into()
        }
        SshAuth::KeyFile { .. } => {
            "Check the key path and passphrase, and that the public key is in the server's authorized_keys.".into()
        }
        SshAuth::Password => "Check the user name and password. Some servers allow keys only.".into(),
    }
}

async fn authenticate(handle: &mut Handle<HostKeyCheck>, hop: &SshHop, secret: &HopSecret) -> Result<()> {
    let host = hop.host.as_str();
    let user = hop.user.as_str();
    let ok = match &hop.auth {
        SshAuth::Password => {
            let pw = secret.password.clone().ok_or_else(|| Error::ssh(host, "no password saved for this host"))?;
            handle.authenticate_password(user, pw).await.map_err(|e| Error::ssh(host, e))?.success()
        }
        SshAuth::KeyFile { path } => {
            let path = expand_home(path);
            let key = keys::load_secret_key(&path, secret.key_passphrase.as_deref())
                .map_err(|e| Error::ssh(host, format!("cannot read key {}: {e}", path.display())))?;
            let hash = handle_rsa_hash(handle).await;
            handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(|e| Error::ssh(host, e))?
                .success()
        }
        SshAuth::Agent { socket } => {
            let mut agent = match socket {
                Some(path) => keys::agent::client::AgentClient::connect_uds(expand_home(path)).await,
                None => keys::agent::client::AgentClient::connect_env().await,
            }
            .map_err(|e| Error::ssh(host, format!("SSH agent not reachable: {e}")))?;
            let started = Instant::now();
            let mut keys: Vec<_> = agent
                .request_identities()
                .await
                .map_err(|e| Error::ssh(host, format!("SSH agent: {e}")))?
                .iter()
                .map(|id| id.public_key().into_owned())
                .collect();
            if keys.is_empty() {
                return Err(Error::ssh(host, "the SSH agent has no keys loaded"));
            }
            // The key this server took last time goes first: servers allow only a few tries.
            let place = format!("{user}@{host}:{}", hop.port);
            if let Some(known) = ACCEPTED.lock().unwrap().get(&place) {
                if let Some(i) = keys.iter().position(|k| k == known) {
                    keys[..=i].rotate_right(1);
                }
            }
            let hash = handle_rsa_hash(handle).await;
            let mut ok = false;
            for (tried, key) in keys.into_iter().enumerate() {
                let res = handle
                    .authenticate_publickey_with(user, key.clone(), hash, &mut agent)
                    .await
                    .map_err(|e| Error::ssh(host, e))?;
                if res.success() {
                    tracing::info!(
                        "signed in to {place} with agent key {} of the agent's keys in {:?}",
                        tried + 1,
                        started.elapsed()
                    );
                    ACCEPTED.lock().unwrap().insert(place, key);
                    ok = true;
                    break;
                }
            }
            ok
        }
    };

    if ok {
        Ok(())
    } else {
        Err(Error::ssh(host, format!("{user}@{host} rejected the credentials")))
    }
}

/// The agent key each server last accepted, by `user@host:port`.
static ACCEPTED: LazyLock<Mutex<HashMap<String, keys::PublicKey>>> = LazyLock::new(Default::default);

async fn handle_rsa_hash(handle: &Handle<HostKeyCheck>) -> Option<HashAlg> {
    handle.best_supported_rsa_hash().await.ok().flatten().flatten()
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}
