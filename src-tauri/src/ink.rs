//! The e-ink endpoint: API v1 for the PocketBook app in `ink/`, served on the laptop's Wi-Fi address while a pairing
//! token exists. Every answer comes from the same session and row operations the list window uses.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::group::{self, Counts, ReviewRow};
use crate::score::{ReviewState, Tier};
use crate::session::Session;
use crate::store::Secrets;
use crate::tefter::{self, TefterView};

pub const PORT: u16 = 7878;
const TOKEN_KEY: &str = "ink-token";
const MAX_REQUEST: usize = 16 * 1024;
pub const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECTIONS_PER_PEER: usize = 4;
/// How often the listener checks whether the Wi-Fi address changed, and retries after it couldn't listen.
const ADDRESS_CHECK: Duration = Duration::from_secs(60);

/// What the device gets from `GET /v1/list`: the active workspace's list, without links, settings or secrets.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    workspace: String,
    counts: Counts,
    last_refreshed: Option<DateTime<Utc>>,
    error: Option<String>,
    rows: Vec<Row>,
    tefter: TefterView,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    key: String,
    tab: Tab,
    tier: Tier,
    title: String,
    ticket: Option<String>,
    age_hours: i64,
    waiting: bool,
    /// The row holds a PR of mine, so hiding it says "Hide" rather than "Not mine".
    holds_mine: bool,
    draft: Option<Draft>,
}

/// The list window's tabs, keyed as in `src/tabs.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Tab {
    NeedsReview,
    ReReview,
    Mine,
    WaitingOnAuthor,
    Approved,
    Stale,
    Mentioned,
    Hidden,
}

/// An agent's draft on one of the row's PRs; `linked` when one of them has a link to open.
#[derive(Debug, Serialize)]
struct Draft {
    linked: bool,
}

fn tab(row: &ReviewRow) -> Tab {
    if row.summary.hidden {
        return Tab::Hidden;
    }
    match row.summary.state {
        ReviewState::NeedsReview => Tab::NeedsReview,
        ReviewState::ReReview => Tab::ReReview,
        ReviewState::Mine => Tab::Mine,
        ReviewState::WaitingOnAuthor => Tab::WaitingOnAuthor,
        ReviewState::Approved => Tab::Approved,
        ReviewState::Stale => Tab::Stale,
        ReviewState::Mentioned => Tab::Mentioned,
    }
}

impl From<ReviewRow> for Row {
    fn from(row: ReviewRow) -> Self {
        let drafts: Vec<_> = row.members.iter().filter_map(|m| m.agent_draft.as_ref()).collect();
        Self {
            tab: tab(&row),
            // As the list window draws it.
            tier: if row.summary.hidden { Tier::Low } else { row.summary.tier },
            title: row.summary.title,
            ticket: row.ticket,
            age_hours: row.summary.age_hours,
            waiting: row.summary.actionable,
            holds_mine: row.members.iter().any(|m| m.state == Some(ReviewState::Mine)),
            draft: (!drafts.is_empty()).then(|| Draft { linked: drafts.iter().any(|d| d.host.is_some()) }),
            key: row.key,
        }
    }
}

pub fn list(session: &Session, today: chrono::NaiveDate) -> List {
    let status = session.status();
    let mut rows = status.items;
    // The list window shows its Mine tab newest first (`newestFirst` in `src/format.ts`); the other rows keep their places.
    let slots: Vec<usize> = (0..rows.len()).filter(|&i| tab(&rows[i]) == Tab::Mine).collect();
    let mut mine: Vec<ReviewRow> = slots.iter().map(|&i| rows[i].clone()).collect();
    mine.sort_by_key(|r| r.newest_age_hours);
    for (slot, row) in slots.into_iter().zip(mine) {
        rows[slot] = row;
    }
    List {
        workspace: session.settings().active().map(|w| w.name.clone()).unwrap_or_default(),
        counts: status.counts,
        last_refreshed: status.last_refreshed,
        error: status.error.as_deref().map(|e| without_links(&without_paths(e, session.data_dir()))),
        rows: rows.into_iter().map(Row::from).collect(),
        tefter: {
            let mut tefter = session.tefter(today);
            tefter.problem = tefter.problem.map(|p| without_paths(&p, session.data_dir()));
            tefter
        },
    }
}

/// A file error names its path in Rado's data folder, under the user's profile: the device gets the last name only.
/// The folders below the data folder have no spaces, so a path ends at a space or the `:` before the error.
fn without_paths(text: &str, data_dir: &std::path::Path) -> String {
    let (dir, dir_name) = (data_dir.display().to_string(), data_dir.file_name().unwrap_or_default().to_string_lossy());
    if dir.is_empty() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(&dir) {
        out.push_str(&rest[..at]);
        let tail = &rest[at + dir.len()..];
        let end = tail.find([' ', ':']).unwrap_or(tail.len());
        let name = tail[..end].rsplit(['\\', '/']).next().unwrap_or_default();
        out.push_str(if name.is_empty() { &dir_name } else { name });
        rest = &tail[end..];
    }
    out + rest
}

/// A source error can quote the URL a request went to.
fn without_links(text: &str) -> String {
    text.split(' ')
        .map(|word| match word.find("http") {
            Some(at) if word[at..].contains("://") => &word[..at],
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Rado as the endpoint sees it. The app runs `change` through the same path as its commands, so windows get the
/// new snapshot and the poller wakes when asked, and `open` opens links in the browser chosen in settings. `open`
/// waits on the main thread, which may want the session's lock, so it is never called inside `read` or `change`.
pub trait Rado {
    fn read<T>(&self, f: impl FnOnce(&Session) -> T) -> T;
    fn change<T>(&self, f: impl FnOnce(&mut Session) -> T) -> T;
    fn open(&self, urls: Vec<String>) -> Result<(), String>;
}

#[derive(Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub authorization: Option<String>,
    pub if_none_match: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Option<String>,
}

impl Response {
    fn empty(status: u16) -> Self {
        Self { status, etag: None, body: None }
    }

    fn error(status: u16, text: &str) -> Self {
        Self { status, etag: None, body: Some(serde_json::json!({ "error": text }).to_string()) }
    }
}

/// The row or to-do an action is for, by the key or id `GET /v1/list` gave it.
#[derive(Deserialize)]
struct RowAction {
    key: String,
}

/// Answers one request. `token` is the pairing token, `None` once it was removed.
pub fn handle(rado: &impl Rado, token: Option<&str>, request: &Request) -> Response {
    let presented = request.authorization.as_deref().and_then(|a| a.strip_prefix("Bearer "));
    if !matches!((token, presented), (Some(token), Some(presented)) if same(token, presented)) {
        return Response::error(401, "unauthorized");
    }
    let path = request.path.split('?').next().unwrap_or_default();
    match (request.method.as_str(), path) {
        ("GET", "/v1/list") => {
            let today = tefter::today();
            let body = serde_json::to_string(&rado.read(|s| list(s, today))).expect("serializable");
            let mut hasher = DefaultHasher::new();
            body.hash(&mut hasher);
            let etag = format!("\"{:016x}\"", hasher.finish());
            if request.if_none_match.as_deref() == Some(etag.as_str()) {
                return Response { status: 304, etag: Some(etag), body: None };
            }
            Response { status: 200, etag: Some(etag), body: Some(body) }
        }
        ("POST", "/v1/refresh") => {
            rado.change(|s| s.refresh_from_device(Utc::now()));
            Response::empty(204)
        }
        ("POST", "/v1/open") => on_row(rado, request, |_, row| Ok(group::open_urls(&row))),
        ("POST", "/v1/ticket") => on_row(rado, request, |s, row| s.ticket_url(&row.key).map(|url| vec![url])),
        ("POST", "/v1/draft") => on_row(rado, request, draft_urls),
        ("POST", "/v1/hide") => match body::<RowAction>(request) {
            Err(response) => response,
            // One lock for the lookup and the change, so a poll between them can't turn a gone row into a save error.
            // The rest of a save error is a path on the laptop.
            Ok(a) => answer(rado.change(|s| {
                s.row(&a.key).map(|_| s.set_hidden(&a.key, true).map_err(|_| "Changed, but not saved: Rado couldn't save the hidden list".to_string()))
            })),
        },
        ("POST", "/v1/check") => tick(rado, request, true),
        ("POST", "/v1/uncheck") => tick(rado, request, false),
        _ => Response::error(404, "not found"),
    }
}

/// Ticks or unticks the to-do whose id is the request's key. The rest of a save error is a path on the laptop.
fn tick(rado: &impl Rado, request: &Request, done: bool) -> Response {
    let RowAction { key } = match body(request) {
        Ok(action) => action,
        Err(response) => return response,
    };
    let change = tefter::Change::Done { id: key, done };
    match rado.change(|s| if s.tefter_readable() { s.change_tefter(change, tefter::today()).map_err(Some) } else { Err(None) }) {
        Err(None) => Response::error(409, "Rado couldn't read your to-dos; restart Rado on the laptop"),
        Err(Some(e)) if e == tefter::GONE => Response::error(410, &e),
        Err(Some(_)) => Response::error(409, "Changed, but not saved: Rado couldn't save the to-dos"),
        Ok(()) => Response::empty(204),
    }
}

fn body<T: serde::de::DeserializeOwned>(request: &Request) -> Result<T, Response> {
    serde_json::from_slice(&request.body).map_err(|e| Response::error(400, &format!("bad request: {e}")))
}

/// Opens the links `links` finds for the request's row: found in the same read as the row, opened after it.
fn on_row(rado: &impl Rado, request: &Request, links: impl FnOnce(&Session, ReviewRow) -> Result<Vec<String>, String>) -> Response {
    let action = match body::<RowAction>(request) {
        Ok(action) => action,
        Err(response) => return response,
    };
    let found = rado.read(|s| s.row(&action.key).map(|row| links(s, row)));
    answer(found.map(|urls| urls.and_then(|urls| rado.open(urls))))
}

/// 410 when the row is gone, so the device reloads; 409 with Rado's text when the action failed.
fn answer(outcome: Result<Result<(), String>, String>) -> Response {
    match outcome {
        Err(e) => Response::error(410, &e),
        Ok(Err(e)) => Response::error(409, &e),
        Ok(Ok(())) => Response::empty(204),
    }
}

/// Every linked draft among the row's PRs; without one, the session's reason.
fn draft_urls(s: &Session, row: ReviewRow) -> Result<Vec<String>, String> {
    let found: Vec<Result<String, String>> = row.members.iter().map(|m| s.draft_url(m.id)).collect();
    let urls: Vec<String> = found.iter().filter_map(|r| r.clone().ok()).collect();
    if urls.is_empty() {
        return Err(found.into_iter().find_map(Result::err).unwrap_or_default());
    }
    Ok(urls)
}

/// Compares in time that doesn't depend on where the strings differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Reads one whole request: headers, then `Content-Length` bytes of body. Answering before the client finished
/// sending makes Windows reset the connection, and the device sees "connection reset by peer".
async fn read_request(stream: &mut (impl AsyncRead + Unpin)) -> Result<Request, Response> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).await.map_err(|e| Response::error(400, &e.to_string()))?;
        if n == 0 {
            return Err(Response::error(400, "incomplete request"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQUEST {
            return Err(Response::error(413, "request too large"));
        }
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut parsed = httparse::Request::new(&mut headers);
        let head = match parsed.parse(&buf) {
            Ok(httparse::Status::Complete(head)) => head,
            Ok(httparse::Status::Partial) => continue,
            Err(e) => return Err(Response::error(400, &format!("bad request: {e}"))),
        };
        let header = |name: &str| {
            parsed.headers.iter().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| String::from_utf8_lossy(h.value).trim().to_string())
        };
        if header("Transfer-Encoding").is_some() {
            return Err(Response::error(400, "send a Content-Length instead of Transfer-Encoding"));
        }
        let length = match header("Content-Length") {
            None => 0,
            Some(n) => n.parse::<usize>().map_err(|_| Response::error(400, "bad Content-Length"))?,
        };
        // `head` is within `buf`, which is at most MAX_REQUEST long, so this can't underflow.
        if length > MAX_REQUEST - head {
            return Err(Response::error(413, "request too large"));
        }
        if buf.len() < head + length {
            continue;
        }
        return Ok(Request {
            method: parsed.method.unwrap_or_default().to_string(),
            path: parsed.path.unwrap_or_default().to_string(),
            authorization: header("Authorization"),
            if_none_match: header("If-None-Match"),
            body: buf[head..head + length].to_vec(),
        });
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        _ => "Internal Server Error",
    }
}

fn encode(response: &Response) -> Vec<u8> {
    let body = response.body.as_deref().unwrap_or_default();
    let mut head = format!("HTTP/1.1 {} {}\r\nConnection: close\r\n", response.status, reason(response.status));
    if let Some(etag) = &response.etag {
        head.push_str(&format!("ETag: {etag}\r\n"));
    }
    if response.body.is_some() {
        head.push_str(&format!("Content-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    [head.as_bytes(), body.as_bytes()].concat()
}

/// Reads a request, answers it with the token current by then, and closes the connection.
async fn serve<R: Rado + Clone + Send + 'static>(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), rado: R, token: &watch::Receiver<Option<String>>) {
    let response = match read_request(stream).await {
        Err(response) => response,
        Ok(request) => {
            let token = token.borrow().clone();
            // The session's lock is held across a poll's file writes; wait for it off the async threads.
            tokio::task::spawn_blocking(move || handle(&rado, token.as_deref(), &request))
                .await
                .unwrap_or_else(|_| Response::error(500, "Rado failed to answer"))
        }
    };
    let _ = stream.write_all(&encode(&response)).await;
    let _ = stream.shutdown().await;
}

/// One open connection from `peer`; the count drops with it.
struct Slot {
    open: Arc<Mutex<HashMap<IpAddr, usize>>>,
    peer: IpAddr,
}

impl Slot {
    fn take(open: &Arc<Mutex<HashMap<IpAddr, usize>>>, peer: IpAddr) -> Option<Self> {
        let mut counts = open.lock().unwrap_or_else(|e| e.into_inner());
        let count = counts.entry(peer).or_default();
        (*count < CONNECTIONS_PER_PEER).then(|| {
            *count += 1;
            Slot { open: open.clone(), peer }
        })
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut counts = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let count = counts.get_mut(&self.peer).expect("a slot's peer is counted");
        *count -= 1;
        if *count == 0 {
            counts.remove(&self.peer);
        }
    }
}

/// Serves each connection on its own task, cut off after `CONNECTION_TIMEOUT`, so a stranger on the network who
/// connects and sends nothing can't keep the device waiting; a per-address limit bounds what one host can hold open
/// without crowding out the device's own address. A task outlives the listener and reads the token when its request
/// arrives, so a request that arrives after Remove gets 401. Returns when the listener fails, so `run` binds again.
async fn accept<R: Rado + Clone + Send + 'static>(listener: TcpListener, rado: R, token: watch::Receiver<Option<String>>) {
    let open = Arc::new(Mutex::new(HashMap::new()));
    loop {
        let Ok((mut stream, peer)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            return;
        };
        let Some(slot) = Slot::take(&open, peer.ip()) else {
            continue;
        };
        let (rado, token) = (rado.clone(), token.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let _ = tokio::time::timeout(CONNECTION_TIMEOUT, serve(&mut stream, rado, &token)).await;
        });
    }
}

/// The pairing token, kept in Credential Manager and mirrored in memory for the listener.
pub struct Pairing {
    secrets: Box<dyn Secrets>,
    token: watch::Sender<Option<String>>,
    /// Why the device can't reach Rado while a token exists, or why the token couldn't be read. Its lock is held
    /// across every change to the token, so Credential Manager, `token` and `problem` always agree.
    problem: Mutex<Option<String>>,
}

/// What Settings shows about pairing; the token itself never leaves Rust.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct InkStatus {
    paired: bool,
    /// The address the device uses, such as `192.168.1.14:7878`; `None` without a Wi-Fi connection.
    address: Option<String>,
    problem: Option<String>,
}

impl Pairing {
    pub fn load(secrets: Box<dyn Secrets>) -> Self {
        let (token, problem) = match secrets.read(TOKEN_KEY) {
            Ok(token) => (token, None),
            Err(e) => (None, Some(format!("Can't read the pairing token ({e})"))),
        };
        Self { secrets, token: watch::Sender::new(token), problem: Mutex::new(problem) }
    }

    pub fn status(&self) -> InkStatus {
        let (paired, problem) = {
            let problem = self.problem.lock().expect("pairing lock");
            (self.token.borrow().is_some(), problem.clone())
        };
        InkStatus { paired, address: wifi_socket().map(|at| at.to_string()), problem }
    }

    /// Creates a token, replacing any earlier one, which stops working at once.
    pub fn pair(&self) -> Result<(), String> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| format!("Couldn't make a token: {e}"))?;
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let mut problem = self.problem.lock().expect("pairing lock");
        self.secrets.set(TOKEN_KEY, &token)?;
        // Replacing a token keeps the listener as it is, and with it any reason it can't listen.
        if self.token.send_replace(Some(token)).is_none() {
            *problem = None;
        }
        Ok(())
    }

    pub fn unpair(&self) -> Result<(), String> {
        let mut problem = self.problem.lock().expect("pairing lock");
        self.secrets.delete(TOKEN_KEY)?;
        self.token.send_replace(None);
        *problem = None;
        Ok(())
    }

    /// The text of the device's config file, `system/config/rado.cfg` on the PocketBook.
    pub fn config(&self) -> Result<String, String> {
        let token = self.token.borrow().clone().ok_or("Pair a device first")?;
        let host = wifi_address().ok_or("No Wi-Fi connection: connect the laptop to the Wi-Fi the PocketBook uses")?;
        Ok(format!("host={host}\nport={PORT}\ntoken={token}\n"))
    }

    /// Records why the listener can't listen, unless the token went meanwhile.
    fn report(&self, problem: Option<String>) {
        let mut current = self.problem.lock().expect("pairing lock");
        if self.token.borrow().is_some() {
            *current = problem;
        }
    }

    /// Listens on `address()` (the Wi-Fi address and `PORT` in the app) while a token exists, and moves when the
    /// address changes. Off Wi-Fi it listens nowhere, and Settings shows no address.
    pub async fn run<R: Rado + Clone + Send + 'static>(&self, rado: R, address: impl Fn() -> Option<SocketAddrV4>) {
        let mut token = self.token.subscribe();
        loop {
            if token.borrow_and_update().is_none() {
                if token.changed().await.is_err() {
                    return;
                }
                continue;
            }
            let at = address();
            let bound = match at {
                None => None,
                Some(at) => Some(TcpListener::bind(at).await.map_err(|e| format!("Can't listen on {at} ({e})"))),
            };
            self.report(bound.as_ref().and_then(|b| b.as_ref().err().cloned()));
            let serving = async {
                match bound {
                    Some(Ok(listener)) => accept(listener, rado.clone(), token.clone()).await,
                    _ => tokio::time::sleep(ADDRESS_CHECK).await,
                }
            };
            let moved = async {
                loop {
                    tokio::time::sleep(ADDRESS_CHECK).await;
                    if address() != at {
                        return;
                    }
                }
            };
            let mut watching = token.clone();
            tokio::select! {
                () = serving => {}
                () = moved => {}
                _ = watching.wait_for(Option::is_none) => {}
            }
        }
    }
}

/// The Wi-Fi address with `PORT`, where the app listens.
pub fn wifi_socket() -> Option<SocketAddrV4> {
    wifi_address().map(|ip| SocketAddrV4::new(ip, PORT))
}

/// One network adapter, as far as choosing the Wi-Fi address goes.
#[derive(Debug, Clone, Copy)]
struct Adapter {
    wifi: bool,
    up: bool,
    /// Mobile Hotspot's Wi-Fi Direct adapter is Wi-Fi and up, but has no gateway.
    gateway: bool,
    ip: Ipv4Addr,
}

/// The address to listen on: a connected Wi-Fi adapter's. Never the VPN's or a wired one's.
fn choose(adapters: &[Adapter]) -> Option<Ipv4Addr> {
    adapters.iter().find(|a| a.wifi && a.up && a.gateway && !a.ip.is_link_local()).map(|a| a.ip)
}

fn wifi_address() -> Option<Ipv4Addr> {
    choose(&adapters())
}

/// Each adapter's IPv4 addresses, from `GetAdaptersAddresses`.
fn adapters() -> Vec<Adapter> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses,
        IF_TYPE_IEEE80211, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    // u64 words keep the buffer aligned for the structs Windows writes into it.
    let mut buffer: Vec<u64> = Vec::new();
    for _ in 0..3 {
        buffer.resize((size as usize).div_ceil(8), 0);
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `buffer` holds at least `size` writable, aligned bytes.
        let result = unsafe { GetAdaptersAddresses(u32::from(AF_INET), flags, std::ptr::null(), first, &mut size) };
        if result == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if result != NO_ERROR {
            return Vec::new();
        }
        let mut found = Vec::new();
        let mut adapter = first.cast_const();
        // SAFETY: Windows wrote a linked list inside `buffer`, which outlives this walk; each pointer is null or valid,
        // and with AF_INET every unicast address is a SOCKADDR_IN.
        unsafe {
            while let Some(a) = adapter.as_ref() {
                let mut unicast = a.FirstUnicastAddress.cast_const();
                while let Some(u) = unicast.as_ref() {
                    let addr = u.Address.lpSockaddr;
                    if !addr.is_null() && (*addr).sa_family == AF_INET {
                        found.push(Adapter {
                            wifi: a.IfType == IF_TYPE_IEEE80211,
                            up: a.OperStatus == IfOperStatusUp,
                            gateway: !a.FirstGatewayAddress.is_null(),
                            ip: Ipv4Addr::from(u32::from_be((*addr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr)),
                        });
                    }
                    unicast = u.Next.cast_const();
                }
                adapter = a.Next.cast_const();
            }
        }
        return found;
    }
    Vec::new()
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use serde_json::{Value, json};

    use super::*;
    use crate::score::{Provider, ReviewItem};
    use crate::store::tests::TempDir;

    const TOKEN: &str = "pairing-token";

    struct Fake {
        session: Mutex<Session>,
        opened: Mutex<Vec<String>>,
        _dir: TempDir,
    }

    impl Rado for Arc<Fake> {
        fn read<T>(&self, f: impl FnOnce(&Session) -> T) -> T {
            f(&self.session.lock().unwrap())
        }

        fn change<T>(&self, f: impl FnOnce(&mut Session) -> T) -> T {
            f(&mut self.session.lock().unwrap())
        }

        /// The app's `open` waits on the main thread, which takes the session's lock.
        fn open(&self, urls: Vec<String>) -> Result<(), String> {
            assert!(self.session.try_lock().is_ok(), "opened while holding the session's lock");
            self.opened.lock().unwrap().extend(urls);
            Ok(())
        }
    }

    /// The day the fixture's to-dos are listed on.
    const DAY: chrono::NaiveDate = chrono::NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();

    fn refreshed() -> DateTime<Utc> {
        "2026-11-25T09:30:00Z".parse().unwrap()
    }

    fn item(id: i64, provider: Provider, repo: &str, branch: &str, state: ReviewState, score: i32, age_hours: i64) -> ReviewItem {
        ReviewItem {
            id,
            provider,
            number: id + 100,
            title: format!("Change {id}"),
            repo: repo.into(),
            branch: branch.into(),
            author: "Author".into(),
            target: "main".into(),
            release_target: false,
            age_hours,
            created_at: refreshed() - chrono::Duration::hours(age_hours),
            updated_at: None,
            required: false,
            via_group: false,
            draft: false,
            state,
            score,
            tier: Tier::Normal,
            hidden: false,
            approvals: 0,
            objections: 0,
            comments: None,
            mention: None,
            actionable: state.is_actionable(),
        }
    }

    /// Review `pr:1` (urgent, ticket ABC-12, a linked draft); hidden `pr:8`; re-review `pr:4`; an aggregate of a
    /// review and a PR of mine with an unlinked draft; my `pr:6` (older, needs work) and `pr:7` (newer); approved `pr:9`.
    fn fake(name: &str) -> Arc<Fake> {
        use Provider::{Ado, GitHub};
        use ReviewState::*;
        let items = vec![
            ReviewItem { tier: Tier::Urgent, ..item(1, Ado, "api", "feature/ABC-12-login", NeedsReview, 90, 30) },
            ReviewItem { tier: Tier::Urgent, hidden: true, actionable: false, ..item(8, Ado, "api", "chore/deps", NeedsReview, 85, 2) },
            item(4, GitHub, "web", "fix/header", ReReview, 80, 12),
            item(2, GitHub, "web", "feature/shared", NeedsReview, 70, 48),
            item(3, GitHub, "app", "feature/shared", Mine, 60, 47),
            ReviewItem { objections: 1, actionable: true, ..item(6, Ado, "api", "feature/old", Mine, 40, 50) },
            item(7, Ado, "api", "feature/new", Mine, 30, 5),
            item(9, GitHub, "web", "feature/done", Approved, 20, 72),
        ];
        let urls = items.iter().map(|i| (i.id, format!("https://example.test/pr/{}", i.id))).collect();
        let drafts = HashMap::from([(1, Some("https://drafts.example.test/1".to_string())), (3, None)]);
        let (mut session, dir) = crate::session::tests::listing(&format!("ink-{name}"), items, urls, drafts, refreshed());
        let todo = |id: &str, text: &str, day: Option<chrono::NaiveDate>, done_on| tefter::Todo { id: id.into(), text: text.into(), note: String::new(), day, done_on };
        session.set_tefter(vec![
            todo("t1", "Call the bank", DAY.pred_opt(), None),
            tefter::Todo { note: "before 11:00".into(), ..todo("t2", "Pick up the parcel", Some(DAY), None) },
            todo("t3", "Water the plants", Some(DAY), Some(DAY)),
            todo("t4", "Book the dentist", DAY.succ_opt(), None),
            todo("t5", "Read the release notes", None, None),
        ]);
        Arc::new(Fake { session: Mutex::new(session), opened: Mutex::new(Vec::new()), _dir: dir })
    }

    fn request(method: &str, path: &str) -> Request {
        Request { method: method.into(), path: path.into(), authorization: Some(format!("Bearer {TOKEN}")), if_none_match: None, body: Vec::new() }
    }

    fn post(path: &str, body: Value) -> Request {
        Request { body: body.to_string().into_bytes(), ..request("POST", path) }
    }

    fn send(rado: &Arc<Fake>, request: &Request) -> Response {
        handle(rado, Some(TOKEN), request)
    }

    fn opened(rado: &Arc<Fake>) -> Vec<String> {
        rado.opened.lock().unwrap().clone()
    }

    fn get_list(rado: &Arc<Fake>) -> Value {
        let response = send(rado, &request("GET", "/v1/list"));
        assert_eq!(response.status, 200);
        serde_json::from_str(response.body.as_deref().unwrap()).unwrap()
    }

    fn tabs(list: &Value) -> Vec<(String, String)> {
        list["rows"].as_array().unwrap().iter().map(|r| (r["key"].as_str().unwrap().into(), r["tab"].as_str().unwrap().into())).collect()
    }

    fn row<'a>(list: &'a Value, key: &str) -> &'a Value {
        list["rows"].as_array().unwrap().iter().find(|r| r["key"] == key).unwrap()
    }

    #[test]
    fn list_rowsComeInRadosOrder_withTheTabRadoDecides_andMineNewestFirst() {
        let expected = [
            ("pr:1", "needsReview"),
            ("pr:8", "hidden"),
            ("pr:4", "reReview"),
            ("branch:GitHub:feature/shared", "needsReview"),
            ("pr:7", "mine"),
            ("pr:6", "mine"),
            ("pr:9", "approved"),
        ];
        let expected: Vec<(String, String)> = expected.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect();
        assert_eq!(tabs(&get_list(&fake("order"))), expected);
    }

    #[test]
    fn list_carriesTheHeaderAndEachRowsFacts() {
        let list = get_list(&fake("content"));
        assert_eq!(list["workspace"], "Acme");
        assert_eq!(list["counts"], json!({ "reviews": 3, "mine": 1 }));
        assert_eq!((&list["lastRefreshed"], &list["error"]), (&json!("2026-11-25T09:30:00Z"), &Value::Null));
        assert_eq!(
            row(&list, "pr:1"),
            &json!({
                "key": "pr:1", "tab": "needsReview", "tier": "urgent", "title": "Change 1", "ticket": "ABC-12", "ageHours": 30,
                "waiting": true, "holdsMine": false, "draft": { "linked": true }
            })
        );
        let shared = row(&list, "branch:GitHub:feature/shared");
        assert_eq!((&shared["holdsMine"], &shared["draft"]), (&json!(true), &json!({ "linked": false })), "an unlinked draft counts too");
        assert_eq!((&row(&list, "pr:4")["draft"], &row(&list, "pr:4")["ticket"]), (&Value::Null, &Value::Null));
        assert_eq!(row(&list, "pr:8")["tier"], "low", "hidden rows are drawn low, as in the list window");
    }

    #[test]
    fn list_holdsNoLinksSettingsOrSecrets_evenWhenTheSourceErrorQuotesAUrl() {
        let rado = fake("leaks");
        rado.session.lock().unwrap().report("Azure DevOps: network: error sending request for url (https://dev.azure.com/acme/_apis/git)".into());
        let body = send(&rado, &request("GET", "/v1/list")).body.unwrap();
        for leak in ["://", "example.test", "settings", "hasPat", "oken", "saved", "url\""] {
            assert!(!body.contains(leak), "{leak} in {body}");
        }
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["error"], "Azure DevOps: network: error sending request for url (");
    }

    #[test]
    fn list_aSaveError_namesTheFileButNotTheLaptopsFolders() {
        let rado = fake("paths of a user");
        let votes = rado._dir.0.join("workspaces").join("a").join("votes.json");
        // A folder where the file goes makes the write fail as a real save does, naming the file's path.
        std::fs::create_dir_all(&votes).unwrap();
        let failed = crate::queue::write_json_atomic(&votes, &1).unwrap_err();
        let dir = rado._dir.0.display().to_string();
        rado.session.lock().unwrap().report(format!("Couldn't save {failed} · Couldn't save {dir}: denied"));
        assert!(rado.read(|s| s.status().error.unwrap().contains(&dir)), "the list window keeps the path");

        let error = get_list(&rado)["error"].as_str().unwrap().to_string();
        let dir_name = rado._dir.0.file_name().unwrap().to_string_lossy().to_string();
        assert!(error.starts_with("Couldn't save votes.json: ") && error.ends_with(&format!(" · Couldn't save {dir_name}: denied")), "{error}");
        for leak in [dir.as_str(), "\\", "/", "workspaces"] {
            assert!(!error.contains(leak), "{leak} in {error}");
        }
    }

    #[test]
    fn list_sameETag_isNotModified_untilTheListChanges() {
        let rado = fake("etag");
        let first = send(&rado, &request("GET", "/v1/list"));
        let again = Request { if_none_match: first.etag.clone(), ..request("GET", "/v1/list") };
        assert_eq!(send(&rado, &again), Response { status: 304, etag: first.etag.clone(), body: None });

        rado.session.lock().unwrap().set_hidden("pr:4", true).unwrap();
        let changed = send(&rado, &again);
        assert_eq!(changed.status, 200);
        assert_ne!(changed.etag, first.etag);
    }

    #[test]
    fn everyRequest_withoutTheToken_isUnauthorized() {
        let rado = fake("auth");
        let unauthorized = Some(r#"{"error":"unauthorized"}"#);
        let bearer = format!("Bearer {TOKEN}");
        let attempts = [(Some(TOKEN), None), (Some(TOKEN), Some("Bearer wrong")), (Some(TOKEN), Some(TOKEN)), (None, Some(bearer.as_str())), (None, Some("Bearer "))];
        for (token, header) in attempts {
            for path in ["/v1/list", "/v1/refresh", "/v1/open", "/v1/ticket", "/v1/draft", "/v1/hide", "/v1/check", "/v1/uncheck", "/elsewhere"] {
                for method in ["GET", "POST"] {
                    let req = Request { authorization: header.map(String::from), ..post(path, json!({ "key": "pr:4" })) }.with_method(method);
                    let response = handle(&rado, token, &req);
                    assert_eq!((response.status, response.body.as_deref()), (401, unauthorized), "{method} {path} with {header:?}");
                }
            }
        }
        assert!(opened(&rado).is_empty());
        assert_eq!(row(&get_list(&rado), "pr:4")["tab"], "reReview");
        assert!(!rado.change(|s| s.take_wake()), "no refresh asked");
    }

    #[test]
    fn open_opensTheRowsLinksTaggedForTheExtension() {
        let rado = fake("open");
        assert_eq!(send(&rado, &post("/v1/open", json!({ "key": "branch:GitHub:feature/shared" }))).status, 204);
        assert_eq!(opened(&rado), ["https://example.test/pr/2#rado=feature%2Fshared&group", "https://example.test/pr/3#rado=feature%2Fshared&group"]);
    }

    #[test]
    fn ticketAndDraft_openTheirLinks_orAnswerWithRadosReason() {
        let rado = fake("ticket-draft");
        assert_eq!(send(&rado, &post("/v1/ticket", json!({ "key": "pr:1" }))).status, 204);
        assert_eq!(send(&rado, &post("/v1/draft", json!({ "key": "pr:1" }))).status, 204);
        assert_eq!(opened(&rado), ["https://acme.atlassian.net/browse/ABC-12", "https://drafts.example.test/1"]);

        let no_ticket = send(&rado, &post("/v1/ticket", json!({ "key": "pr:4" })));
        assert_eq!((no_ticket.status, no_ticket.body.as_deref()), (409, Some(r#"{"error":"That row's branch names no ticket"}"#)));
        let unlinked = send(&rado, &post("/v1/draft", json!({ "key": "branch:GitHub:feature/shared" })));
        assert_eq!((unlinked.status, unlinked.body.as_deref()), (409, Some(r#"{"error":"That PR has no linked draft now; refresh the list"}"#)));
        assert_eq!(opened(&rado).len(), 2);
    }

    #[test]
    fn hide_takesTheRowOffWhatWaits_intoHidden() {
        let rado = fake("hide");
        assert_eq!(send(&rado, &post("/v1/hide", json!({ "key": "pr:4" }))).status, 204);
        let list = get_list(&rado);
        assert_eq!((&row(&list, "pr:4")["tab"], &row(&list, "pr:4")["waiting"]), (&json!("hidden"), &json!(false)));
        assert_eq!(list["counts"]["reviews"], 2);
    }

    #[test]
    fn hide_changedButNotSaved_saysSoWithoutTheLaptopsPaths() {
        let rado = fake("unsaved");
        // A file where the workspace folders go makes saving the hidden list fail.
        std::fs::write(rado._dir.0.join("workspaces"), "").unwrap();
        let response = send(&rado, &post("/v1/hide", json!({ "key": "pr:4" })));
        let expected = Some(r#"{"error":"Changed, but not saved: Rado couldn't save the hidden list"}"#);
        assert_eq!((response.status, response.body.as_deref()), (409, expected));
        assert_eq!(row(&get_list(&rado), "pr:4")["tab"], "hidden");
    }

    #[test]
    fn rowActions_unknownRow_isGoneWithRadosText_andDoNothing() {
        let rado = fake("gone");
        for path in ["/v1/open", "/v1/ticket", "/v1/draft", "/v1/hide"] {
            let response = send(&rado, &post(path, json!({ "key": "pr:999" })));
            assert_eq!((response.status, response.body.as_deref()), (410, Some(r#"{"error":"That row is gone; refresh the list"}"#)), "{path}");
        }
        assert!(opened(&rado).is_empty());
        assert_eq!(get_list(&rado)["counts"], json!({ "reviews": 3, "mine": 1 }));
    }

    fn todo<'a>(list: &'a Value, id: &str) -> &'a Value {
        ["today", "tomorrow", "later"].iter().flat_map(|day| list["tefter"][day].as_array().unwrap()).find(|t| t["id"] == id).unwrap()
    }

    #[test]
    fn list_carriesTheToDosByDay() {
        let tefter = &fake("tefter").read(|s| serde_json::to_value(list(s, DAY)).unwrap())["tefter"];
        let ids = |day: &str| tefter[day].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!((ids("today"), ids("tomorrow"), ids("later")), (vec!["t1".to_string(), "t2".into(), "t3".into()], vec!["t4".to_string()], vec!["t5".to_string()]));
        assert_eq!(tefter["today"][0], json!({ "id": "t1", "text": "Call the bank", "note": "", "done": false, "carriedFrom": "2026-11-24" }));
        assert_eq!((&tefter["date"], &tefter["problem"]), (&json!("2026-11-25"), &Value::Null));
    }

    #[test]
    fn checkAndUncheck_tickTheToDo() {
        let rado = fake("check");
        assert_eq!(send(&rado, &post("/v1/check", json!({ "key": "t2" }))), Response { status: 204, etag: None, body: None });
        assert_eq!(todo(&get_list(&rado), "t2")["done"], true);
        assert_eq!(send(&rado, &post("/v1/uncheck", json!({ "key": "t2" }))).status, 204);
        assert_eq!(todo(&get_list(&rado), "t2")["done"], false);
    }

    #[test]
    fn check_unknownToDo_isGone() {
        let rado = fake("check-gone");
        let response = send(&rado, &post("/v1/check", json!({ "key": "t9" })));
        assert_eq!((response.status, response.body.as_deref()), (410, Some(r#"{"error":"That to-do is gone"}"#)));
    }

    #[test]
    fn check_changedButNotSaved_saysSoWithoutTheLaptopsPaths() {
        let rado = fake("check-unsaved");
        std::fs::create_dir_all(rado._dir.0.join("tefter.json")).unwrap();
        let response = send(&rado, &post("/v1/check", json!({ "key": "t2" })));
        assert_eq!((response.status, response.body.as_deref()), (409, Some(r#"{"error":"Changed, but not saved: Rado couldn't save the to-dos"}"#)));
        assert_eq!(todo(&get_list(&rado), "t2")["done"], true);
    }

    #[test]
    fn unreadableToDos_showTheFileNotTheLaptopsFolders_andRefuseATick() {
        let rado = fake("check-unreadable");
        rado.change(|s| {
            let path = s.data_dir().join("tefter.json");
            s.set_unreadable_tefter(format!("Cannot read {}: in use", path.display()));
        });
        let problem = get_list(&rado)["tefter"]["problem"].as_str().unwrap().to_string();
        assert!(problem.starts_with("Rado couldn't read your to-dos (Cannot read tefter.json: in use)"), "{problem}");
        let response = send(&rado, &post("/v1/check", json!({ "key": "t2" })));
        assert_eq!((response.status, response.body.as_deref()), (409, Some(r#"{"error":"Rado couldn't read your to-dos; restart Rado on the laptop"}"#)));
    }

    #[test]
    fn refresh_asksTheSessionForAPollNow() {
        let rado = fake("refresh");
        assert_eq!(send(&rado, &request("POST", "/v1/refresh")), Response { status: 204, etag: None, body: None });
        assert!(rado.change(|s| s.take_wake()));
    }

    #[test]
    fn refresh_rightAfterAPollStarted_answersButPollsNoMore() {
        let rado = fake("refresh-again");
        assert!(rado.change(|s| s.begin_poll(Utc::now())).is_some());
        assert_eq!(send(&rado, &request("POST", "/v1/refresh")), Response { status: 204, etag: None, body: None });
        assert!(!rado.change(|s| s.take_wake()));
    }

    #[test]
    fn badBodyOrUnknownRoute_isRefused() {
        let rado = fake("bad");
        assert_eq!(send(&rado, &post("/v1/hide", json!({ "row": "pr:4" }))).status, 400);
        assert_eq!(send(&rado, &request("POST", "/v1/open")).status, 400, "no body");
        for (method, path) in [("POST", "/v1/hidden"), ("GET", "/v1/open"), ("GET", "/v1/refresh"), ("POST", "/v1/list"), ("GET", "/v2/list"), ("GET", "/v1/check")] {
            assert_eq!(send(&rado, &post(path, json!({ "key": "pr:4", "hidden": false })).with_method(method)).status, 404, "{method} {path}");
        }
        assert_eq!(send(&rado, &request("GET", "/v1/list?x=1")).status, 200);
        assert!(opened(&rado).is_empty());
        assert_eq!(row(&get_list(&rado), "pr:8")["tab"], "hidden", "nothing shows a hidden row");
    }

    impl Request {
        fn with_method(self, method: &str) -> Self {
            Request { method: method.into(), ..self }
        }
    }

    /// The contract with the device: ink-core parses this file.
    #[test]
    fn writeListFixture() {
        let body = serde_json::to_string_pretty(&fake("fixture").read(|s| list(s, DAY))).unwrap() + "\n";
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ink/fixtures");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("list.json"), body).unwrap();
    }

    async fn read(bytes: &[u8]) -> Result<Request, u16> {
        read_request(&mut &bytes[..]).await.map_err(|r| r.status)
    }

    #[tokio::test]
    async fn readRequest_readsTheHeadersTheEndpointUses() {
        let request = read(b"GET /v1/list HTTP/1.1\r\nauthorization: Bearer t\r\nIf-None-Match: \"e1\"\r\n\r\n").await.unwrap();
        let read = (request.method.as_str(), request.path.as_str(), request.authorization.as_deref(), request.if_none_match.as_deref());
        assert_eq!(read, ("GET", "/v1/list", Some("Bearer t"), Some("\"e1\"")));
        assert!(request.body.is_empty());
    }

    #[tokio::test]
    async fn readRequest_readsTheBodyItsLengthNames() {
        let request = read(b"POST /v1/hide HTTP/1.1\r\nContent-Length: 4\r\n\r\nbodyEXTRA").await.unwrap();
        assert_eq!((request.path.as_str(), &request.body[..]), ("/v1/hide", &b"body"[..]));
    }

    #[tokio::test]
    async fn readRequest_refusesWhatItCantReadWhole_withoutPanicking() {
        let huge = format!("GET / HTTP/1.1\r\nX: {}\r\n", "a".repeat(MAX_REQUEST));
        let cases: [(&[u8], u16); 7] = [
            (b"POST / HTTP/1.1\r\nContent-Length: 99999999999999999999\r\n\r\n", 400),
            (b"POST / HTTP/1.1\r\nContent-Length: 18446744073709551615\r\n\r\n", 413),
            (b"POST / HTTP/1.1\r\nContent-Length: 20000\r\n\r\n", 413),
            (b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nshort", 400),
            (b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", 400),
            (b"GET / HTTP/1.1\r\n", 400),
            (huge.as_bytes(), 413),
        ];
        for (bytes, status) in cases {
            assert_eq!(read(bytes).await.err(), Some(status), "{}", String::from_utf8_lossy(&bytes[..40.min(bytes.len())]));
        }
        assert!(read(b"GET /\xff\xfe HTTP/1.1\r\n\r\n").await.is_err());
    }

    /// Over a real socket, a request whose headers arrive in two parts is read whole before the answer.
    #[tokio::test]
    async fn accept_answersOnlyAfterTheWholeRequestArrived() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let rado = fake("socket");
        let (_sender, token) = watch::channel(Some(TOKEN.to_string()));
        tokio::spawn(accept(listener, rado.clone(), token));

        let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
        client.write_all(b"GET /v1/list HTTP/1.1\r\nHost: x\r\n").await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        client.write_all(format!("Authorization: Bearer {TOKEN}\r\n\r\n").as_bytes()).await.unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).await.unwrap();

        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    }

    #[tokio::test]
    async fn accept_aSilentConnection_doesntKeepTheDeviceWaiting() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let rado = fake("silent");
        let (_sender, token) = watch::channel(Some(TOKEN.to_string()));
        tokio::spawn(accept(listener, rado, token));

        let _silent = tokio::net::TcpStream::connect(address).await.unwrap();
        let mut device = tokio::net::TcpStream::connect(address).await.unwrap();
        device.write_all(format!("GET /v1/list HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\r\n").as_bytes()).await.unwrap();
        let mut answer = String::new();
        tokio::time::timeout(Duration::from_secs(1), device.read_to_string(&mut answer)).await.expect("the device waited").unwrap();

        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    }

    #[tokio::test]
    async fn accept_oneAddress_holdsAtMostFourConnections_untilOneCloses() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (_sender, token) = watch::channel(Some(TOKEN.to_string()));
        tokio::spawn(accept(listener, fake("limit"), token));
        let ask = || async move {
            let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
            let _ = client.write_all(format!("GET /v1/list HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\n\r\n").as_bytes()).await;
            let mut answer = String::new();
            let _ = tokio::time::timeout(Duration::from_secs(1), client.read_to_string(&mut answer)).await.expect("no answer");
            answer
        };

        let mut silent = Vec::new();
        for _ in 0..CONNECTIONS_PER_PEER {
            silent.push(tokio::net::TcpStream::connect(address).await.unwrap());
        }
        assert_eq!(ask().await, "", "a fifth connection is closed unanswered");
        silent.pop();

        let mut answered = false;
        for _ in 0..50 {
            if ask().await.starts_with("HTTP/1.1 200 OK\r\n") {
                answered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(answered, "a closed connection frees its place");
    }

    /// Remove then pair again binds while a connection from the old listener is still open.
    #[tokio::test]
    async fn accept_aConnectionOutlivingItsListener_doesntBlockBindingAgain() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (_sender, token) = watch::channel(Some(TOKEN.to_string()));
        let serving = tokio::spawn(accept(listener, fake("rebind"), token));
        let _silent = tokio::net::TcpStream::connect(address).await.unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        serving.abort();
        let _ = serving.await;

        TcpListener::bind(address).await.expect("binds again");
    }

    /// Whether connecting to `at` succeeds (`open`) or fails within about two seconds.
    async fn becomes(at: SocketAddrV4, open: bool) -> bool {
        for _ in 0..100 {
            if tokio::net::TcpStream::connect(at).await.is_ok() == open {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    #[tokio::test]
    async fn run_listensOnlyWhileATokenExists() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let at = SocketAddrV4::new(Ipv4Addr::LOCALHOST, free);
        let pairing = Arc::new(Pairing::load(Box::new(crate::store::tests::MemorySecrets::default())));
        let (running, rado) = (pairing.clone(), fake("run"));
        tokio::spawn(async move { running.run(rado, move || Some(at)).await });

        pairing.pair().unwrap();
        assert!(becomes(at, true).await, "paired: listening");
        pairing.unpair().unwrap();
        assert!(becomes(at, false).await, "removed: not listening");
        assert_eq!(pairing.status().problem, None);
    }

    #[tokio::test]
    async fn run_cantListen_saysWhy_untilTheTokenIsRemoved() {
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = SocketAddrV4::new(Ipv4Addr::LOCALHOST, taken.local_addr().unwrap().port());
        let pairing = Arc::new(Pairing::load(Box::new(crate::store::tests::MemorySecrets::default())));
        let (running, rado) = (pairing.clone(), fake("cant-listen"));
        tokio::spawn(async move { running.run(rado, move || Some(at)).await });

        pairing.pair().unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(pairing.status().problem.is_some_and(|p| p.starts_with(&format!("Can't listen on {at}"))));
        pairing.pair().unwrap();
        assert!(pairing.status().problem.is_some(), "a new token doesn't free the port");

        pairing.unpair().unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(pairing.status().problem, None);
    }

    #[tokio::test]
    async fn run_keepsTheReasonTheTokenCouldntBeRead_untilPaired() {
        let secrets = crate::store::tests::MemorySecrets::default();
        secrets.fail_reads(true);
        let pairing = Arc::new(Pairing::load(Box::new(secrets.clone())));
        let (running, rado) = (pairing.clone(), fake("unreadable"));
        tokio::spawn(async move { running.run(rado, || None).await });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(pairing.status().problem.is_some_and(|p| p.starts_with("Can't read the pairing token")));

        pairing.pair().unwrap();
        assert_eq!(pairing.status().problem, None);
    }

    #[test]
    fn choose_takesTheConnectedWifiAdapterWithAGateway() {
        let adapter = |wifi, up, gateway, ip: [u8; 4]| Adapter { wifi, up, gateway, ip: Ipv4Addr::from(ip) };
        let vpn = adapter(false, true, true, [10, 212, 0, 5]);
        let hotspot = adapter(true, true, false, [192, 168, 137, 1]);
        let wifi = adapter(true, true, true, [192, 168, 1, 14]);
        assert_eq!(choose(&[vpn, hotspot, wifi]), Some(Ipv4Addr::new(192, 168, 1, 14)));
        assert_eq!(choose(&[vpn, hotspot, Adapter { up: false, ..wifi }]), None);
        assert_eq!(choose(&[adapter(true, true, true, [169, 254, 3, 4])]), None);
    }

    #[test]
    fn pairing_createsReplacesAndRemovesTheToken() {
        let secrets = crate::store::tests::MemorySecrets::default();
        let pairing = Pairing::load(Box::new(secrets.clone()));
        assert!(!pairing.status().paired);
        assert_eq!(pairing.config(), Err("Pair a device first".into()));

        pairing.pair().unwrap();
        let first = secrets.get(TOKEN_KEY).unwrap();
        assert_eq!(first.len(), 43, "32 random bytes, base64url");
        pairing.pair().unwrap();
        let second = secrets.get(TOKEN_KEY).unwrap();
        assert_ne!(first, second);
        assert!(pairing.status().paired);
        assert_eq!(pairing.token.borrow().as_deref(), Some(second.as_str()));

        pairing.unpair().unwrap();
        assert_eq!((secrets.get(TOKEN_KEY), pairing.status().paired), (None, false));
    }
}
