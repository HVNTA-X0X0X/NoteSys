//! iCloud through CloudKit JS.
//!
//! Apple offers CloudKit to web pages (CloudKit JS, `https://cdn.apple-cloudkit.com/ck/2/cloudkit.js`)
//! and to Apple's own platforms, not to desktop programs. So NoteSys does the browser's part with a
//! small page: NoteSys listens on 127.0.0.1, opens `http://127.0.0.1:<port>/ck/<secret>/` in the
//! user's browser, the page signs in with `setUpAuth()` / `whenUserSignsIn()` and then does what NoteSys
//! asks (list, upload, download, delete in the user's *private* CloudKit database, the note as a
//! `CKAsset`). To the rest of the app this is just another [`CloudProvider`], so merging, conflict
//! copies and the auto-save queue work unchanged.
//!
//! The cost of that design is stated plainly in the UI: iCloud syncs while the page's tab is open.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::provider::{CloudProvider, RemoteFile};
use super::{CloudError, Result};

pub const BRIDGE_JS: &str = include_str!("../../assets/cloud/cloudkit_bridge.js");
pub const CLOUDKIT_JS_URL: &str = "https://cdn.apple-cloudkit.com/ck/2/cloudkit.js";
/// The default port. It is fixed because Apple's dashboard wants the page's origin listed.
pub const DEFAULT_PORT: u16 = 17420;
/// The page counts as connected if it asked for work within this long.
const ALIVE: Duration = Duration::from_secs(45);
const POLL_WAIT: Duration = Duration::from_secs(20);
const MAX_BODY: usize = 256 << 20;
const MAX_CONCURRENT_CONNS: usize = 8;

/// What the user sets up in Apple's CloudKit Dashboard.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudKitConfig {
    /// e.g. `iCloud.com.example.notesys`
    pub container: String,
    /// The API token made for that container.
    pub api_token: String,
    /// `development` or `production`.
    pub environment: String,
    pub port: u16,
}

impl std::fmt::Debug for CloudKitConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "CloudKitConfig(container={:?}, has_token={}, environment={:?}, port={})",
            self.container,
            !self.api_token.trim().is_empty(),
            self.environment,
            self.port
        )
    }
}

impl Default for CloudKitConfig {
    fn default() -> Self {
        Self { container: String::new(), api_token: String::new(), environment: "development".into(), port: DEFAULT_PORT }
    }
}

impl CloudKitConfig {
    pub fn is_set(&self) -> bool {
        !self.container.trim().is_empty() && !self.api_token.trim().is_empty()
    }
}

#[derive(Debug)]
struct Command {
    id: u64,
    kind: String,
    args: Value,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Command>,
    replies: HashMap<u64, Value>,
    blobs_out: HashMap<u64, Vec<u8>>,
    blobs_in: HashMap<u64, Vec<u8>>,
    next_id: u64,
    last_poll: Option<Instant>,
    user: Option<String>,
    closed: bool,
}

struct Inner {
    state: Mutex<State>,
    cv: Condvar,
    token: String,
    config: CloudKitConfig,
    active_conns: std::sync::atomic::AtomicUsize,
}

/// The listener and the work queue.
pub struct Bridge {
    inner: Arc<Inner>,
    pub port: u16,
}

impl Bridge {
    pub fn start(config: CloudKitConfig) -> Result<Bridge> {
        let listener = TcpListener::bind(("127.0.0.1", config.port)).map_err(|e| CloudError::Network(format!("cannot listen on 127.0.0.1:{} for the iCloud page: {e}", config.port)))?;
        let port = listener.local_addr().map_err(|e| CloudError::Network(e.to_string()))?.port();
        let inner = Arc::new(Inner {
            state: Mutex::new(State::default()),
            cv: Condvar::new(),
            token: super::b64url(&super::random_bytes::<18>()),
            config,
            active_conns: std::sync::atomic::AtomicUsize::new(0),
        });
        let i2 = inner.clone();
        std::thread::spawn(move || {
            use std::sync::atomic::Ordering;
            for stream in listener.incoming() {
                if i2.state.lock().map(|s| s.closed).unwrap_or(true) {
                    break;
                }
                if let Ok(mut s) = stream {
                    let cur = i2.active_conns.fetch_add(1, Ordering::AcqRel);
                    if cur >= MAX_CONCURRENT_CONNS {
                        i2.active_conns.fetch_sub(1, Ordering::AcqRel);
                        respond(&mut s, 503, "text/plain", b"busy");
                        continue;
                    }
                    let i3 = i2.clone();
                    std::thread::spawn(move || {
                        struct Guard(Arc<Inner>);
                        impl Drop for Guard {
                            fn drop(&mut self) {
                                self.0.active_conns.fetch_sub(1, Ordering::AcqRel);
                            }
                        }
                        let _g = Guard(i3.clone());
                        let _ = handle(s, &i3, port);
                    });
                }
            }
        });
        Ok(Bridge { inner, port })
    }

    /// The address to open in the browser.
    pub fn page_url(&self) -> String {
        format!("http://127.0.0.1:{}/ck/{}/", self.port, self.inner.token)
    }

    pub fn is_alive(&self) -> bool {
        self.inner.state.lock().map(|s| s.last_poll.is_some_and(|t| t.elapsed() < ALIVE)).unwrap_or(false)
    }

    /// The signed-in iCloud user, once the page reports it.
    pub fn user(&self) -> Option<String> {
        self.inner.state.lock().ok().and_then(|s| s.user.clone())
    }

    pub fn close(&self) {
        if let Ok(mut s) = self.inner.state.lock() {
            s.closed = true;
        }
        self.inner.cv.notify_all();
        // wake the accept loop so it can see `closed`
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }

    /// Hand a command to the page and wait for its answer.
    fn call(&self, kind: &str, args: Value, blob: Option<Vec<u8>>, wait: Duration) -> Result<(Value, Option<Vec<u8>>)> {
        let mut s = self.inner.state.lock().map_err(|_| CloudError::Data("bridge busy".into()))?;
        if !s.last_poll.is_some_and(|t| t.elapsed() < ALIVE) || s.user.is_none() {
            return Err(CloudError::Network("not connected to the browser: open the iCloud page from Settings > Cloud & Sync and sign in".into()));
        }
        s.next_id += 1;
        let id = s.next_id;
        if let Some(b) = blob {
            s.blobs_out.insert(id, b);
        }
        s.queue.push_back(Command { id, kind: kind.to_string(), args });
        self.inner.cv.notify_all();
        let deadline = Instant::now() + wait;
        loop {
            if let Some(r) = s.replies.remove(&id) {
                s.blobs_out.remove(&id);
                let blob = s.blobs_in.remove(&id);
                return match r.get("error").and_then(|e| e.as_str()) {
                    Some(e) => Err(CloudError::Data(format!("iCloud: {e}"))),
                    None => Ok((r, blob)),
                };
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || s.closed {
                s.blobs_out.remove(&id);
                return Err(CloudError::Network("timed out waiting for the iCloud page".into()));
            }
            s = self.inner.cv.wait_timeout(s, left).map_err(|_| CloudError::Data("bridge busy".into()))?.0;
        }
    }
}

// ---- the tiny web server -------------------------------------------------------------------------

fn respond(s: &mut TcpStream, status: u16, ctype: &str, body: &[u8]) {
    let csp = if ctype.starts_with("text/html") {
        "Content-Security-Policy: default-src 'none'; script-src 'self' https://cdn.apple-cloudkit.com; style-src 'unsafe-inline'; connect-src 'self' https://*.apple-cloudkit.com https://*.icloud.com; frame-ancestors 'none'\r\n"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n{csp}Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s
        .write_all(head.as_bytes())
        .and_then(|_| s.write_all(body))
        .and_then(|_| s.flush());
    let _ = s.shutdown(std::net::Shutdown::Write);
}

fn page(config: &CloudKitConfig) -> String {
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>NoteSys + iCloud</title><style>body{{font-family:system-ui,sans-serif;max-width:34em;margin:3em auto;padding:0 1em;color:#222}}#status{{padding:.8em 1em;border-radius:8px;background:#eef;margin:1em 0}}#status.ok{{background:#e6f7e9}}#status.error{{background:#fde8e8}}</style></head><body><h2>NoteSys &amp; iCloud</h2><div id=status>Loading CloudKit...</div><div id=apple-sign-in-button></div><div id=apple-sign-out-button></div><p>Container: <code>{}</code> ({})</p><script src=\"{}\"></script><script src=\"bridge.js\"></script></body></html>",
        escape(&config.container),
        escape(&config.environment),
        CLOUDKIT_JS_URL
    )
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn handle(mut s: TcpStream, inner: &Inner, port: u16) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 16384];
    let head_end = loop {
        let n = s.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        if raw.len() > 64 * 1024 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let (method, target) = {
        let mut p = first.split_whitespace();
        (p.next().unwrap_or("").to_string(), p.next().unwrap_or("").to_string())
    };
    let header = |name: &str| lines.clone().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
    // Only this computer's own page may talk to the bridge (a web page elsewhere cannot, even by DNS tricks).
    let host_ok = header("host").is_some_and(|h| h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}"));
    if !host_ok {
        respond(&mut s, 403, "text/plain", b"forbidden");
        return Ok(());
    }
    if method == "POST"
        && let Some(origin) = header("origin")
        && origin != format!("http://127.0.0.1:{port}")
        && origin != format!("http://localhost:{port}")
    {
        respond(&mut s, 403, "text/plain", b"forbidden origin");
        return Ok(());
    }
    // Validate the secret token path BEFORE reading any request body (prevents pre-auth RAM DoS).
    let prefix = format!("/ck/{}/", inner.token);
    let Some(path) = target.strip_prefix(&prefix) else {
        respond(&mut s, 404, "text/plain", b"not found");
        return Ok(());
    };
    let path = path.split('?').next().unwrap_or("");
    let is_chunked = header("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let mut body = raw[head_end..].to_vec();
    if is_chunked {
        while !(body.ends_with(b"\r\n0\r\n\r\n") || body == b"0\r\n\r\n") {
            let n = s.read(&mut buf)?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&buf[..n]);
            if body.len() > MAX_BODY {
                respond(&mut s, 413, "text/plain", b"too large");
                return Ok(());
            }
        }
        let mut decoded = Vec::new();
        let mut cur = body.as_slice();
        while let Some(pos) = cur.windows(2).position(|w| w == b"\r\n") {
            let sz_str = std::str::from_utf8(&cur[..pos]).unwrap_or("").split(';').next().unwrap_or("").trim();
            let Ok(sz) = usize::from_str_radix(sz_str, 16) else { break };
            cur = &cur[pos + 2..];
            if sz == 0 || cur.len() < sz {
                break;
            }
            decoded.extend_from_slice(&cur[..sz]);
            cur = &cur[sz..];
            if cur.starts_with(b"\r\n") {
                cur = &cur[2..];
            }
        }
        body = decoded;
    } else {
        let clen: usize = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
        if clen > MAX_BODY {
            respond(&mut s, 413, "text/plain", b"too large");
            return Ok(());
        }
        while body.len() < clen {
            let n = s.read(&mut buf)?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&buf[..n]);
            if body.len() > MAX_BODY {
                respond(&mut s, 413, "text/plain", b"too large");
                return Ok(());
            }
        }
        body.truncate(clen);
    }
    match (method.as_str(), path) {
        ("GET", "") => respond(&mut s, 200, "text/html; charset=utf-8", page(&inner.config).as_bytes()),
        ("GET", "bridge.js") => respond(&mut s, 200, "application/javascript", BRIDGE_JS.as_bytes()),
        ("GET", "config") => respond(&mut s, 200, "application/json", json!({"container": inner.config.container, "apiToken": inner.config.api_token, "environment": inner.config.environment}).to_string().as_bytes()),
        ("POST", "state") => {
            let v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            if let Ok(mut st) = inner.state.lock() {
                st.user = v.get("signedIn").and_then(|b| b.as_bool()).filter(|b| *b).and_then(|_| v.get("user").and_then(|u| u.as_str()).map(str::to_string));
                st.last_poll = Some(Instant::now());
            }
            inner.cv.notify_all();
            respond(&mut s, 200, "application/json", b"{}");
        }
        ("GET", "poll") => {
            let deadline = Instant::now() + POLL_WAIT;
            let mut st = inner.state.lock().map_err(|_| std::io::Error::other("busy"))?;
            st.last_poll = Some(Instant::now());
            loop {
                if st.closed {
                    drop(st);
                    respond(&mut s, 410, "text/plain", b"closed");
                    return Ok(());
                }
                if let Some(c) = st.queue.pop_front() {
                    let has_blob = st.blobs_out.contains_key(&c.id);
                    drop(st);
                    let mut args = c.args;
                    if let Value::Object(m) = &mut args {
                        m.insert("blob".into(), json!(c.id));
                        m.insert("hasBlob".into(), json!(has_blob));
                    }
                    respond(&mut s, 200, "application/json", json!({"id": c.id, "kind": c.kind, "args": args}).to_string().as_bytes());
                    return Ok(());
                }
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    drop(st);
                    respond(&mut s, 204, "text/plain", b"");
                    return Ok(());
                }
                st = inner.cv.wait_timeout(st, left).map_err(|_| std::io::Error::other("busy"))?.0;
                st.last_poll = Some(Instant::now());
            }
        }
        ("GET", p) if p.starts_with("blob/") => {
            let id: u64 = p[5..].parse().unwrap_or(0);
            let data = inner.state.lock().ok().and_then(|st| st.blobs_out.get(&id).cloned());
            match data {
                Some(d) => respond(&mut s, 200, "application/octet-stream", &d),
                None => respond(&mut s, 404, "text/plain", b"no such blob"),
            }
        }
        ("POST", p) if p.starts_with("blob/") => {
            let id: u64 = p[5..].parse().unwrap_or(0);
            let accepted = inner.state.lock().is_ok_and(|mut st| {
                if id > 0 && id <= st.next_id && st.blobs_in.len() < 32 {
                    st.blobs_in.insert(id, body);
                    true
                } else {
                    false
                }
            });
            if accepted {
                respond(&mut s, 200, "application/json", b"{}");
            } else {
                respond(&mut s, 400, "text/plain", b"invalid blob id");
            }
        }
        ("POST", p) if p.starts_with("reply/") => {
            let id: u64 = p[6..].parse().unwrap_or(0);
            let v: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({"error": "unreadable reply"}));
            let accepted = inner.state.lock().is_ok_and(|mut st| {
                if id > 0 && id <= st.next_id && st.replies.len() < 64 {
                    st.replies.insert(id, v);
                    true
                } else {
                    false
                }
            });
            inner.cv.notify_all();
            if accepted {
                respond(&mut s, 200, "application/json", b"{}");
            } else {
                respond(&mut s, 400, "text/plain", b"invalid reply id");
            }
        }
        _ => respond(&mut s, 404, "text/plain", b"not found"),
    }
    Ok(())
}

// ---- the provider -----------------------------------------------------------------------------------

/// Notes in the user's private iCloud (CloudKit) database.
pub struct CloudKitProvider {
    bridge: Arc<Bridge>,
}

const WAIT: Duration = Duration::from_secs(120);

impl CloudKitProvider {
    pub fn new(bridge: Arc<Bridge>) -> Self {
        Self { bridge }
    }

    fn file(v: &Value) -> Option<RemoteFile> {
        Some(RemoteFile {
            id: v.get("id")?.as_str()?.to_string(),
            name: v.get("name")?.as_str()?.to_string(),
            size: v.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
            modified: v.get("modified").and_then(|m| m.as_str()).and_then(|m| DateTime::parse_from_rfc3339(m).ok()).map(|d| d.with_timezone(&Utc)).unwrap_or_else(Utc::now),
            rev: v.get("rev").and_then(|r| r.as_str()).unwrap_or("").to_string(),
        })
    }
}

impl CloudProvider for CloudKitProvider {
    fn id(&self) -> &'static str {
        "icloud"
    }

    fn list(&self) -> Result<Vec<RemoteFile>> {
        let (r, _) = self.bridge.call("list", json!({}), None, WAIT)?;
        Ok(r.get("files").and_then(|f| f.as_array()).into_iter().flatten().filter_map(Self::file).filter(|f| f.name.to_lowercase().ends_with(".notesysnote") || f.name.to_lowercase().ends_with(".notes")).collect())
    }

    fn download(&self, f: &RemoteFile) -> Result<Vec<u8>> {
        let (_, blob) = self.bridge.call("download", json!({"id": f.id}), None, WAIT)?;
        blob.ok_or_else(|| CloudError::Data("iCloud sent no file".into()))
    }

    fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile> {
        let args = match existing {
            Some(e) => json!({"name": name, "existingId": e.id, "existingRev": e.rev}),
            None => json!({"name": name, "newId": uuid::Uuid::new_v4().to_string()}),
        };
        let (r, _) = self.bridge.call("upload", args, Some(data.to_vec()), WAIT)?;
        if r.get("conflict").and_then(|c| c.as_bool()) == Some(true) {
            return Err(CloudError::Conflict);
        }
        r.get("file").and_then(Self::file).ok_or_else(|| CloudError::Data("iCloud did not describe the saved note".into()))
    }

    fn trash(&self, f: &RemoteFile) -> Result<()> {
        self.bridge.call("delete", json!({"id": f.id, "rev": f.rev}), None, WAIT).map(|_| ())
    }

    fn share_link(&self, _f: &RemoteFile) -> Result<String> {
        Err(CloudError::Unsupported("iCloud sharing is done in Apple's own apps; NoteSys keeps notes in your private iCloud database".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command as Proc, Stdio};

    /// A stand-in for CloudKit JS: records in memory, change tags that move on every save, and the same
    /// response shapes the real library documents (hasErrors, errors[].serverErrorCode, records[]).
    const FAKE_CLOUDKIT: &str = r#"
const bridge = require(process.argv[2]);
const records = new Map();   // recordName -> {recordName, recordChangeTag, fields:{name,size,data:{downloadURL}}, modified}
const blobs = new Map();
let tag = 0;
let signedIn = process.env.ALREADY_SIGNED_IN === '1';
const CloudKit = {
  configure(c) { this.cfg = c; },
  getDefaultContainer() {
    return {
      setUpAuth: async () => (signedIn ? { userRecordName: '_user42' } : null),
      whenUserSignsIn: async () => { await new Promise((r) => setTimeout(r, 50)); signedIn = true; return { userRecordName: '_user42' }; },
      privateCloudDatabase: {
        async performQuery(q) {
          if (q.recordType !== 'NoteSysNote') return { hasErrors: true, errors: [{ serverErrorCode: 'BAD_REQUEST', reason: 'type' }] };
          return { hasErrors: false, moreComing: false, records: [...records.values()] };
        },
        async fetchRecords(names) {
          const r = records.get(names[0]);
          return r ? { hasErrors: false, records: [r] } : { hasErrors: true, errors: [{ serverErrorCode: 'NOT_FOUND', reason: 'no record' }] };
        },
        async saveRecords(list) {
          const rec = list[0];
          const cur = records.get(rec.recordName);
          if (cur && cur.recordChangeTag !== rec.recordChangeTag) return { hasErrors: true, errors: [{ serverErrorCode: 'CONFLICT', reason: 'changed' }] };
          const bytes = Buffer.from(await rec.fields.data.value.arrayBuffer());
          const url = 'http://fake.invalid/' + rec.recordName + '/${f}';
          blobs.set(url.replace('${f}', 'note'), bytes);
          const saved = { recordName: rec.recordName, recordType: rec.recordType, recordChangeTag: 'tag' + (++tag), modified: { timestamp: Date.now() }, fields: { name: rec.fields.name, size: rec.fields.size, data: { value: { downloadURL: url } } } };
          records.set(rec.recordName, saved);
          return { hasErrors: false, records: [saved] };
        },
        async deleteRecords(list) {
          const cur = records.get(list[0].recordName);
          if (!cur) return { hasErrors: true, errors: [{ serverErrorCode: 'NOT_FOUND', reason: 'gone' }] };
          if (list[0].recordChangeTag && cur.recordChangeTag !== list[0].recordChangeTag) return { hasErrors: true, errors: [{ serverErrorCode: 'CONFLICT' }] };
          records.delete(list[0].recordName);
          return { hasErrors: false, records: [] };
        },
      },
    };
  },
};
const realFetch = globalThis.fetch;
const fetchWithCdn = async (url, opts) => {
  if (String(url).startsWith('http://fake.invalid/')) { const b = blobs.get(String(url)); return new Response(b, { status: b ? 200 : 404 }); }
  return realFetch(url, opts);
};
bridge.run({ fetch: fetchWithCdn, CloudKit, base: process.argv[3], setStatus: (t) => console.error('[page] ' + t) })
  .then(() => process.exit(0), (e) => { console.error('bridge failed', e); process.exit(1); });
"#;

    fn node() -> Option<std::path::PathBuf> {
        ["node", "/opt/node22/bin/node"].iter().map(std::path::PathBuf::from).find(|p| Proc::new(p).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()))
    }

    fn cfg() -> CloudKitConfig {
        CloudKitConfig { container: "iCloud.test.notesys".into(), api_token: "tok123".into(), environment: "development".into(), port: 0 }
    }

    #[test]
    fn the_page_and_the_server_only_talk_to_the_right_caller() {
        let b = Bridge::start(cfg()).unwrap();
        let get = |host: &str, path: &str| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", b.port)).unwrap();
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            out
        };
        let url = b.page_url();
        let path = url.strip_prefix(&format!("http://127.0.0.1:{}", b.port)).unwrap().to_string();
        let ok = get(&format!("127.0.0.1:{}", b.port), &path);
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("cloudkit.js") && ok.contains("apple-sign-in-button"), "{ok}");
        assert!(ok.contains(CLOUDKIT_JS_URL));
        assert!(get("evil.example", &path).starts_with("HTTP/1.1 403"), "a foreign Host header is refused");
        assert!(get(&format!("127.0.0.1:{}", b.port), "/ck/wrongtoken/").starts_with("HTTP/1.1 404"), "without the secret nothing is served");
        let cfgjson = get(&format!("127.0.0.1:{}", b.port), &format!("{path}config"));
        assert!(cfgjson.contains("iCloud.test.notesys") && cfgjson.contains("tok123"));
        let js = get(&format!("127.0.0.1:{}", b.port), &format!("{path}bridge.js"));
        assert!(js.contains("setUpAuth") && js.contains("whenUserSignsIn") && js.contains("privateCloudDatabase"));
        b.close();
    }

    #[test]
    fn without_the_page_calls_fail_fast_with_an_instruction() {
        let b = Bridge::start(cfg()).unwrap();
        let p = CloudKitProvider::new(Arc::new(b));
        let e = p.list().unwrap_err();
        assert!(matches!(e, CloudError::Network(ref m) if m.contains("sign in")), "{e:?}");
        assert!(super::super::autosync::is_offline_error(&e.to_string()));
    }

    #[test]
    fn the_real_page_script_and_the_provider_work_together_against_a_fake_cloudkit() {
        let Some(node) = node() else {
            eprintln!("node is not installed: skipping the CloudKit bridge test");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bridge.js"), BRIDGE_JS).unwrap();
        std::fs::write(dir.path().join("run.js"), FAKE_CLOUDKIT).unwrap();
        let bridge = Arc::new(Bridge::start(cfg()).unwrap());
        let base = bridge.page_url();
        let mut child = Proc::new(node).arg(dir.path().join("run.js")).arg(dir.path().join("bridge.js")).arg(&base).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        // The page signs in (the fake asks for sign-in first) and starts polling.
        for _ in 0..200 {
            if bridge.user().is_some() && bridge.is_alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(bridge.user().as_deref(), Some("_user42"), "whenUserSignsIn() completed");
        let p = CloudKitProvider::new(bridge.clone());
        assert!(p.list().unwrap().is_empty());
        // upload a new note, list it, read it back
        let f1 = p.upload("Lecture 4.notesysnote", b"first version", None).unwrap();
        assert_eq!(f1.name, "Lecture 4.notesysnote");
        assert_eq!(f1.size, 13);
        let listed = p.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].rev, f1.rev);
        assert_eq!(p.download(&listed[0]).unwrap(), b"first version");
        // update with the current change tag works and moves the tag on
        let f2 = p.upload("Lecture 4.notesysnote", b"second version", Some(&f1)).unwrap();
        assert_ne!(f2.rev, f1.rev);
        assert_eq!(p.download(&f2).unwrap(), b"second version");
        // an update made with a stale tag is a Conflict, and the stored note is untouched
        assert_eq!(p.upload("Lecture 4.notesysnote", b"stale edit", Some(&f1)).unwrap_err(), CloudError::Conflict);
        assert_eq!(p.download(&f2).unwrap(), b"second version");
        // delete
        p.trash(&f2).unwrap();
        assert!(p.list().unwrap().is_empty());
        assert!(p.share_link(&f2).is_err());
        // a binary note with every byte value survives the trip
        let all: Vec<u8> = (0..=255u8).cycle().take(70_000).collect();
        let f3 = p.upload("bin.notesysnote", &all, None).unwrap();
        assert_eq!(p.download(&f3).unwrap(), all);
        bridge.close();
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_page_that_is_already_signed_in_skips_the_button() {
        let Some(node) = node() else { return };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bridge.js"), BRIDGE_JS).unwrap();
        std::fs::write(dir.path().join("run.js"), FAKE_CLOUDKIT).unwrap();
        let bridge = Arc::new(Bridge::start(cfg()).unwrap());
        let mut child = Proc::new(node).arg(dir.path().join("run.js")).arg(dir.path().join("bridge.js")).arg(bridge.page_url()).env("ALREADY_SIGNED_IN", "1").stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        for _ in 0..200 {
            if bridge.user().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(bridge.user().is_some());
        bridge.close();
        let _ = child.kill();
        let _ = child.wait();
    }
}
