//! AfterSale fork: headless engine (Windows, feature `aftersale-headless`).
//!
//! The AfterSale controlled program starts `AfterSaleRD.exe --server` and is the only user interface the
//! customer sees. This build has no UI at all:
//!
//! - **Connection manager in-process.** Upstream starts a separate `--cm` process (the accept window) for
//!   every incoming connection. Here the `--server` process itself serves the `_cm` pipe with a headless
//!   [`InvokeUiCM`], so file transfer and the other CM-side logic keep working, nothing is shown, and the
//!   control pipe below sees every connection. `--cm` (only started if that pipe is not up) runs the same
//!   headless CM in its own process; every other UI entry point exits.
//! - **Control pipe** `\\.\pipe\AfterSaleRD\query_aftersale`, ACL = current user + SYSTEM, only when the
//!   environment variable [`TOKEN_ENV`] holds a token (>= 16 chars). Newline-delimited JSON, one request and
//!   one response per line; every request carries the token:
//!   - `{"token":"…","cmd":"status","host":"1.2.3.4:21116"}` → `{"ok":true,"id":"…","online":true,
//!     "online_state":42,"key_confirmed":true,"host_key_confirmed":true,"elevated":false,
//!     "clients":[{"conn_id":1,"peer_id":"…","name":"…","kind":"remote","authorized":true}]}`
//!   - `{"token":"…","cmd":"set_password","password":"…"}` → `{"ok":true}` (permanent password, live)
//!   - `{"token":"…","cmd":"disconnect_all"}` → `{"ok":true,"closed":2}` (manual close, the peer does not
//!     auto-retry)
//!   - errors: `{"ok":false,"error":"…"}`

use crate::ui_cm_interface::{Client, ConnectionManager, InvokeUiCM};
use hbb_common::{
    config::{self, Config},
    futures::StreamExt as _,
    log,
    tokio::{
        self,
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    },
};
use serde_derive::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

/// Pipe postfix of the control pipe (`Config::ipc_path` → `\\.\pipe\<APP_NAME>\query_aftersale`).
pub const API_POSTFIX: &str = "_aftersale";
/// Environment variable carrying the control-pipe token (set by the AfterSale program when it starts us).
pub const TOKEN_ENV: &str = "AFTERSALE_API_TOKEN";
const MAX_LINE: usize = 64 * 1024;
/// Minimum gap between two automatic elevation requests.
const ELEVATION_RETRY: Duration = Duration::from_secs(30);

#[derive(Serialize, Clone, Debug)]
struct ClientInfo {
    conn_id: i32,
    peer_id: String,
    name: String,
    /// remote | file | port_forward | camera | terminal
    kind: &'static str,
    authorized: bool,
}

impl From<&Client> for ClientInfo {
    fn from(c: &Client) -> Self {
        let kind = if c.is_file_transfer {
            "file"
        } else if c.is_terminal {
            "terminal"
        } else if c.is_view_camera {
            "camera"
        } else if !c.port_forward.is_empty() {
            "port_forward"
        } else {
            "remote"
        };
        ClientInfo {
            conn_id: c.id,
            peer_id: c.peer_id.clone(),
            name: c.name.clone(),
            kind,
            authorized: c.authorized,
        }
    }
}

lazy_static::lazy_static! {
    /// Connections known to the headless CM of this process.
    static ref CLIENTS: Mutex<BTreeMap<i32, ClientInfo>> = Default::default();
    static ref LAST_ELEVATION_REQUEST: Mutex<Option<Instant>> = Default::default();
}
static CM_IN_SERVER: AtomicBool = AtomicBool::new(false);

/// Connection manager without a window.
#[derive(Clone, Default)]
pub struct HeadlessCm;

impl InvokeUiCM for HeadlessCm {
    fn add_connection(&self, client: &Client) {
        let info = ClientInfo::from(client);
        log::info!(
            "aftersale cm: connection {} from {} ({}) kind={} authorized={}",
            info.conn_id,
            info.peer_id,
            info.name,
            info.kind,
            info.authorized
        );
        CLIENTS.lock().unwrap().insert(info.conn_id, info);
    }

    fn remove_connection(&self, id: i32, close: bool) {
        log::info!("aftersale cm: connection {} ended (close={})", id, close);
        let empty = {
            let mut clients = CLIENTS.lock().unwrap();
            clients.remove(&id);
            clients.is_empty()
        };
        if empty {
            *LAST_ELEVATION_REQUEST.lock().unwrap() = None;
        }
    }

    fn new_message(&self, id: i32, _text: String) {
        log::info!("aftersale cm: chat message from connection {} ignored (no UI)", id);
    }

    fn change_theme(&self, _dark: String) {}

    fn change_language(&self) {}

    /// Upstream shows an "elevate" button while the portable service is not running. Without a window:
    /// when this process is already elevated (the AfterSale program was run as administrator) no UAC
    /// prompt is needed, so request the portable service right away (the peer can then see and operate
    /// UAC dialogs). When not elevated, do nothing; the peer can still request elevation itself, which
    /// shows the UAC prompt to the customer.
    fn show_elevation(&self, show: bool) {
        if !show {
            *LAST_ELEVATION_REQUEST.lock().unwrap() = None;
            return;
        }
        if !crate::ui_cm_interface::can_elevate() || !crate::platform::is_elevated(None).unwrap_or(false) {
            return;
        }
        let id = {
            let mut last = LAST_ELEVATION_REQUEST.lock().unwrap();
            if last.map(|t| t.elapsed() < ELEVATION_RETRY).unwrap_or(false) {
                return;
            }
            let id = CLIENTS
                .lock()
                .unwrap()
                .values()
                .find(|c| c.kind == "remote" && c.authorized)
                .map(|c| c.conn_id);
            if id.is_some() {
                *last = Some(Instant::now());
            }
            id
        };
        if let Some(id) = id {
            log::info!("aftersale cm: elevated, requesting the portable service via connection {}", id);
            crate::ui_cm_interface::elevate_portable(id);
        }
    }

    fn update_voice_call_state(&self, client: &Client) {
        if client.incoming_voice_call {
            log::info!("aftersale cm: voice call from connection {} not answered (no UI)", client.id);
        }
    }

    fn file_transfer_log(&self, action: &str, log: &str) {
        log::info!("aftersale cm: file transfer {}: {}", action, log);
    }
}

/// Called by `--server` before the server starts: headless CM + control pipe in this process.
pub fn start_in_server() {
    CM_IN_SERVER.store(true, Ordering::SeqCst);
    if let Err(e) = std::thread::Builder::new()
        .name("aftersale-cm".into())
        .spawn(|| {
            crate::ui_cm_interface::start_ipc(ConnectionManager {
                ui_handler: HeadlessCm,
            })
        })
    {
        log::error!("aftersale: cannot start the headless connection manager: {}", e);
    }
    match std::env::var(TOKEN_ENV) {
        Ok(token) if token.len() >= 16 => {
            if let Err(e) = std::thread::Builder::new()
                .name("aftersale-api".into())
                .spawn(move || run_api(token))
            {
                log::error!("aftersale: cannot start the control pipe: {}", e);
            }
        }
        _ => log::warn!("aftersale: {} not set, control pipe disabled", TOKEN_ENV),
    }
}

/// Replaces the UI entry point of the non-Flutter build: `--cm` runs the headless CM in this process
/// (fallback, normally the `--server` process serves `_cm` itself); anything else has no UI and exits.
pub fn start_ui(args: &[String]) {
    if args.first().map(|a| a == "--cm").unwrap_or(false) {
        log::warn!("aftersale: separate --cm process started (the in-server CM was not reachable)");
        crate::ui_cm_interface::start_ipc(ConnectionManager {
            ui_handler: HeadlessCm,
        });
    } else {
        log::info!("aftersale: headless build, no UI for {:?}", args);
    }
}

#[tokio::main(flavor = "current_thread")]
async fn run_api(token: String) {
    let mut incoming = match crate::ipc::new_listener(API_POSTFIX).await {
        Ok(i) => i,
        Err(e) => {
            log::error!("aftersale: control pipe not available: {}", e);
            return;
        }
    };
    log::info!("aftersale: control pipe ready (cm in server: {})", CM_IN_SERVER.load(Ordering::SeqCst));
    while let Some(result) = incoming.next().await {
        match result {
            Ok(stream) => {
                let token = token.clone();
                tokio::spawn(async move {
                    let (r, mut w) = tokio::io::split(stream);
                    let mut reader = BufReader::new(r);
                    let mut line = String::new();
                    loop {
                        line.clear();
                        let n = match (&mut reader).take(MAX_LINE as u64 + 1).read_line(&mut line).await {
                            Ok(n) => n,
                            Err(e) => {
                                log::debug!("aftersale: control pipe read: {}", e);
                                break;
                            }
                        };
                        if n == 0 {
                            break;
                        }
                        if n > MAX_LINE {
                            log::warn!("aftersale: control pipe request too long, closing");
                            break;
                        }
                        let mut resp = handle(line.trim_end(), &token);
                        resp.push('\n');
                        if w.write_all(resp.as_bytes()).await.is_err() || w.flush().await.is_err() {
                            break;
                        }
                    }
                });
            }
            Err(e) => log::error!("aftersale: control pipe accept: {}", e),
        }
    }
}

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    token: String,
    #[serde(default)]
    cmd: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    password: String,
}

/// `keys_confirmed` is keyed like `RendezvousMediator::get_host_prefix` (private there): the whole `ip:port` for an
/// IPv4 address, only the first label for a host name (`rd.example.com:21116` -> `rd`).
fn host_key_confirmed(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    let first = host.split('.').next().unwrap_or(host);
    let prefix = if first.parse::<i32>().is_ok() { host } else { first };
    Config::get_host_key_confirmed(host) || Config::get_host_key_confirmed(prefix)
}

fn err(msg: &str) -> String {
    serde_json::json!({ "ok": false, "error": msg }).to_string()
}

/// Constant-time comparison (length is not secret).
fn token_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn handle(line: &str, token: &str) -> String {
    let req: Request = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(_) => return err("bad request"),
    };
    if !token_eq(&req.token, token) {
        log::warn!("aftersale: control pipe request with a wrong token");
        return err("unauthorized");
    }
    match req.cmd.as_str() {
        "status" => {
            let online_state = config::get_online_state();
            let clients: Vec<ClientInfo> = CLIENTS.lock().unwrap().values().cloned().collect();
            serde_json::json!({
                "ok": true,
                "id": Config::get_id(),
                "online": online_state > 0,
                "online_state": online_state,
                "key_confirmed": Config::get_key_confirmed(),
                "host_key_confirmed": host_key_confirmed(&req.host),
                "elevated": crate::platform::is_elevated(None).unwrap_or(false),
                "cm_in_server": CM_IN_SERVER.load(Ordering::SeqCst),
                "clients": clients,
            })
            .to_string()
        }
        "set_password" => {
            if req.password.is_empty() || req.password.len() > 128 {
                return err("invalid password");
            }
            if Config::set_permanent_password(&req.password) {
                log::info!("aftersale: permanent password changed through the control pipe");
                serde_json::json!({ "ok": true }).to_string()
            } else {
                err("password rejected")
            }
        }
        "disconnect_all" => {
            let ids: Vec<i32> = CLIENTS.lock().unwrap().keys().cloned().collect();
            for id in &ids {
                crate::ui_cm_interface::close(*id);
            }
            log::info!("aftersale: disconnect_all closed {} connection(s)", ids.len());
            serde_json::json!({ "ok": true, "closed": ids.len() }).to_string()
        }
        _ => err("unknown command"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_compare() {
        assert!(token_eq("abcdefghijklmnop", "abcdefghijklmnop"));
        assert!(!token_eq("abcdefghijklmnop", "abcdefghijklmnoq"));
        assert!(!token_eq("abc", "abcd"));
    }

    #[test]
    fn rejects_bad_requests() {
        assert!(handle("not json", "t").contains("bad request"));
        assert!(handle(r#"{"token":"x","cmd":"status"}"#, "t").contains("unauthorized"));
        assert!(handle(r#"{"token":"t","cmd":"nope"}"#, "t").contains("unknown command"));
        assert!(handle(r#"{"token":"t","cmd":"set_password","password":""}"#, "t").contains("invalid password"));
    }
}
