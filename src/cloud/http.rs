//! A small blocking HTTP client.
//!
//! On Windows requests go through WinHTTP, so TLS (the system certificate store, TLS 1.2 / 1.3),
//! the user's proxy settings and redirects behave like the rest of the system. On other systems
//! only plain `http://` works (the loopback servers of the tests and local gateways); an `https://`
//! URL is refused with a clear error instead of being sent in the clear.

use super::{CloudError, Result};

#[derive(Debug, Clone, Default)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout_secs: u32,
}

impl HttpRequest {
    pub fn new(method: &str, url: impl Into<String>) -> Self {
        Self { method: method.to_string(), url: url.into(), headers: Vec::new(), body: Vec::new(), timeout_secs: 60 }
    }
    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }
    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.to_string(), v.into()));
        self
    }
    pub fn bearer(self, token: &str) -> Self {
        self.header("Authorization", format!("Bearer {token}"))
    }
    pub fn body(mut self, b: Vec<u8>) -> Self {
        self.body = b;
        self
    }
    pub fn json(self, v: &serde_json::Value) -> Self {
        let b = serde_json::to_vec(v).unwrap_or_default();
        self.header("Content-Type", "application/json").body(b)
    }
    pub fn form(self, pairs: &[(&str, &str)]) -> Self {
        let b = pairs.iter().map(|(k, v)| format!("{}={}", super::url_encode(k), super::url_encode(v))).collect::<Vec<_>>().join("&");
        self.header("Content-Type", "application/x-www-form-urlencoded").body(b.into_bytes())
    }
}

#[derive(Debug, Clone, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> Result<serde_json::Value> {
        serde_json::from_slice(&self.body).map_err(|e| CloudError::Data(format!("unreadable answer: {e}")))
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    /// The response itself when it is a success, otherwise the matching error.
    pub fn checked(self) -> Result<Self> {
        match self.status {
            200..=299 => Ok(self),
            401 | 403 => Err(CloudError::Auth(format!("{} {}", self.status, self.text().chars().take(160).collect::<String>()))),
            409 | 412 => Err(CloudError::Conflict),
            s => Err(CloudError::Http { status: s, body: self.text() }),
        }
    }
}

pub trait HttpClient: Send + Sync {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse>;
}

/// The client for this platform. Redirects are followed by [`Following`], never by the system
/// client, so the rules below (no secrets sent to another site, no https to http) always apply.
pub fn default_client() -> std::sync::Arc<dyn HttpClient> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(Following(winhttp::WinHttpClient::new()))
    }
    #[cfg(all(not(windows), test))]
    {
        std::sync::Arc::new(Following(PlainClient))
    }
    #[cfg(all(not(windows), not(test)))]
    {
        struct UnsupportedClient;
        impl HttpClient for UnsupportedClient {
            fn send(&self, _request: &HttpRequest) -> Result<HttpResponse> {
                Err(CloudError::Unsupported("Cloud connections require Windows WinHTTP".into()))
            }
        }
        std::sync::Arc::new(UnsupportedClient)
    }
}

/// Follows redirects around a client that answers exactly one request at a time.
///
/// * Sends `Accept-Encoding: gzip, deflate` (when not already set) and transparently decompresses
///   compressed responses up to `MAX_HTTP_RESPONSE_BYTES`.
/// * Respects `429 Too Many Requests` and `503 Service Unavailable` with `Retry-After` (capped at 5 s,
///   max 2 retries for idempotent methods or explicit `Retry-After`).
/// * A redirect to another site (host or port) drops every header that can carry a secret:
///   `Authorization`, `Cookie`, and anything named like a key, token or secret. So an API key or
///   sign-in token never reaches a server the user did not choose.
/// * https to http is refused outright.
/// * 303 (and 301/302 after a POST) turn into a GET without a body; 307/308 repeat the request.
pub struct Following<C: HttpClient>(pub C);

impl<C: HttpClient> HttpClient for Following<C> {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
        let mut req = req.clone();
        if !req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("accept-encoding")) {
            req.headers.push(("Accept-Encoding".into(), "gzip, deflate".into()));
        }
        for _ in 0..6 {
            let resp = send_with_rate_limit(&self.0, &req)?;
            let moved = matches!(resp.status, 301 | 302 | 303 | 307 | 308);
            let Some(loc) = resp.header("Location").filter(|_| moved) else {
                return decode_compressed_response(resp);
            };
            let next = resolve_location(&req.url, loc)?;
            let (from_https, from_host, from_port, _) = split_url(&req.url)?;
            let (to_https, to_host, to_port, _) = split_url(&next)?;
            if from_https && !to_https {
                return Err(CloudError::Network("a redirect from https to plain http was refused".into()));
            }
            if !from_host.eq_ignore_ascii_case(&to_host) || from_port != to_port {
                req.headers.retain(|(k, _)| !is_secret_header(k));
            }
            if resp.status == 303 || (matches!(resp.status, 301 | 302) && !req.method.eq_ignore_ascii_case("GET") && !req.method.eq_ignore_ascii_case("HEAD")) {
                req.method = "GET".into();
                req.body.clear();
                req.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type") && !k.eq_ignore_ascii_case("content-length"));
            }
            req.url = next;
        }
        Err(CloudError::Network("too many redirects".into()))
    }
}

/// Hard cap on any single HTTP response body so a hostile or broken remote server cannot OOM NoteSys.
const MAX_HTTP_RESPONSE_BYTES: usize = 256 * 1024 * 1024;
const MAX_RATE_LIMIT_WAIT_MS: u64 = 5_000;

/// Parse an HTTP `Retry-After` header (integer seconds, clamped to 5 s).
pub fn parse_retry_after(value: &str) -> Option<std::time::Duration> {
    let secs = value.trim().parse::<u64>().ok()?;
    Some(std::time::Duration::from_millis((secs.saturating_mul(1000)).min(MAX_RATE_LIMIT_WAIT_MS)))
}

fn is_idempotent_method(method: &str) -> bool {
    matches!(method.to_ascii_uppercase().as_str(), "GET" | "HEAD" | "PROPFIND" | "OPTIONS")
}

fn send_with_rate_limit<C: HttpClient>(client: &C, req: &HttpRequest) -> Result<HttpResponse> {
    let mut attempt = 0u32;
    loop {
        let resp = client.send(req)?;
        let retryable_status = resp.status == 429 || resp.status == 503;
        let has_retry_after = resp.header("Retry-After").is_some();
        if retryable_status && attempt < 2 && (is_idempotent_method(&req.method) || has_retry_after) {
            let wait = resp
                .header("Retry-After")
                .and_then(parse_retry_after)
                .unwrap_or_else(|| std::time::Duration::from_millis(250 * (1 << attempt)));
            std::thread::sleep(wait.min(std::time::Duration::from_millis(MAX_RATE_LIMIT_WAIT_MS)));
            attempt += 1;
            continue;
        }
        return Ok(resp);
    }
}

/// Decompress `gzip` or `deflate` HTTP response bodies with a strict `MAX_HTTP_RESPONSE_BYTES` cap.
pub fn decode_compressed_response(mut resp: HttpResponse) -> Result<HttpResponse> {
    use std::io::Read;
    let enc = resp.header("Content-Encoding").map(|v| v.trim().to_ascii_lowercase());
    let Some(enc) = enc else { return Ok(resp) };
    if enc.is_empty() || enc == "identity" || resp.body.is_empty() {
        return Ok(resp);
    }
    let limit = MAX_HTTP_RESPONSE_BYTES as u64;
    let mut out = Vec::new();
    match enc.as_str() {
        "gzip" => {
            let dec = flate2::read::GzDecoder::new(resp.body.as_slice());
            dec.take(limit + 1)
                .read_to_end(&mut out)
                .map_err(|e| CloudError::Network(format!("gzip decode failed: {e}")))?;
        }
        "deflate" => {
            let dec = flate2::read::ZlibDecoder::new(resp.body.as_slice());
            dec.take(limit + 1)
                .read_to_end(&mut out)
                .map_err(|e| CloudError::Network(format!("deflate decode failed: {e}")))?;
        }
        _ => return Ok(resp),
    }
    if out.len() > MAX_HTTP_RESPONSE_BYTES {
        return Err(CloudError::Network("compressed HTTP response exceeded 256 MiB safety limit".into()));
    }
    resp.body = out;
    resp.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-encoding"));
    Ok(resp)
}

fn reject_crlf(label: &str, value: &str) -> Result<()> {
    if value.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err(CloudError::Network(format!("rejected invalid control character in HTTP {label}")));
    }
    Ok(())
}

/// Headers that must not follow a redirect to another site.
pub fn is_secret_header(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["authorization", "cookie", "key", "token", "secret", "password"].iter().any(|w| n.contains(w))
}

/// The absolute address a `Location` header points to.
pub fn resolve_location(base: &str, loc: &str) -> Result<String> {
    let loc = loc.trim();
    if loc.starts_with("http://") || loc.starts_with("https://") {
        return Ok(loc.to_string());
    }
    let (https, host, port, path) = split_url(base)?;
    let scheme = if https { "https" } else { "http" };
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    let origin = if port == if https { 443 } else { 80 } { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{port}") };
    if let Some(rest) = loc.strip_prefix("//") {
        return Ok(format!("{scheme}://{rest}"));
    }
    if loc.starts_with('/') {
        return Ok(format!("{origin}{loc}"));
    }
    if loc.is_empty() || loc.contains("://") {
        return Err(CloudError::Network(format!("unusable redirect address {loc:?}")));
    }
    let dir = path.split('?').next().unwrap_or("/");
    let dir = &dir[..dir.rfind('/').map_or(0, |i| i + 1)];
    Ok(format!("{origin}{dir}{loc}"))
}

/// Split `scheme://host[:port]/path?query` into its parts.
pub fn split_url(url: &str) -> Result<(bool, String, u16, String)> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(CloudError::Data(format!("not an http(s) address: {url}")));
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let default_port = if https { 443 } else { 80 };
    let (host, port) = if let Some(rest_v6) = authority.strip_prefix('[') {
        match rest_v6.split_once(']') {
            Some((h, "")) => (h.to_string(), default_port),
            Some((h, tail)) if tail.starts_with(':') && tail[1..].chars().all(|c| c.is_ascii_digit()) && tail.len() > 1 => {
                (h.to_string(), tail[1..].parse().unwrap_or(default_port))
            }
            _ => return Err(CloudError::Data(format!("invalid IPv6 host in {url}"))),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
                (h.to_string(), p.parse().unwrap_or(default_port))
            }
            _ => (authority.to_string(), default_port),
        }
    };
    if host.is_empty() {
        return Err(CloudError::Data(format!("no host in {url}")));
    }
    Ok((https, host, port, path))
}

// ---- plain HTTP/1.1 over a socket ---------------------------------------------------------------

#[cfg(test)]
pub struct PlainClient;

#[cfg(test)]
impl HttpClient for PlainClient {
    fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
        use std::io::{Read, Write};
        use std::net::{TcpStream, ToSocketAddrs};
        use std::time::Duration;
        let url = req.url.clone();
        let (https, host, port, path) = split_url(&url)?;
        if https {
            return Err(CloudError::Unsupported("https needs the Windows build (WinHTTP); this system only sends plain http".into()));
        }
        let addr = (host.as_str(), port).to_socket_addrs().map_err(|e| CloudError::Network(e.to_string()))?.next().ok_or_else(|| CloudError::Network(format!("cannot resolve {host}")))?;
        let t = Duration::from_secs(req.timeout_secs.max(1) as u64);
        let mut s = TcpStream::connect_timeout(&addr, t).map_err(|e| CloudError::Network(e.to_string()))?;
        let _ = s.set_read_timeout(Some(t));
        let _ = s.set_write_timeout(Some(t));
        reject_crlf("method", &req.method)?;
        reject_crlf("path", &path)?;
        reject_crlf("host", &host)?;
        let host_hdr = if host.contains(':') { format!("[{host}]") } else { host.clone() };
        let mut head = format!("{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: NoteSys\r\n", req.method, path, if port == 80 { host_hdr } else { format!("{host_hdr}:{port}") });
        for (k, v) in &req.headers {
            reject_crlf("header name", k)?;
            reject_crlf("header value", v)?;
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        if !req.body.is_empty() || matches!(req.method.as_str(), "POST" | "PUT" | "PATCH") {
            head.push_str(&format!("Content-Length: {}\r\n", req.body.len()));
        }
        head.push_str("\r\n");
        s.write_all(head.as_bytes()).and_then(|_| s.write_all(&req.body)).map_err(|e| CloudError::Network(e.to_string()))?;
        let mut raw = Vec::new();
        s.take(MAX_HTTP_RESPONSE_BYTES as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|e| CloudError::Network(e.to_string()))?;
        if raw.len() > MAX_HTTP_RESPONSE_BYTES {
            return Err(CloudError::Network("HTTP response exceeded 256 MiB safety limit".into()));
        }
        parse_response(&raw)
    }
}

#[cfg(test)]
fn parse_response(raw: &[u8]) -> Result<HttpResponse> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| CloudError::Network("truncated answer".into()))?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut body = raw[split + 4..].to_vec();
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("");
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| CloudError::Network(format!("bad status line: {status_line}")))?;
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
    let chunked = headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked"));
    if chunked {
        body = dechunk(&body)?;
    } else if let Some(n) = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse::<usize>().ok()) {
        body.truncate(n);
    }
    Ok(HttpResponse { status, headers, body })
}

#[cfg(test)]
fn dechunk(mut b: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n").ok_or_else(|| CloudError::Network("bad chunk".into()))?;
        let size = usize::from_str_radix(std::str::from_utf8(&b[..eol]).unwrap_or("").split(';').next().unwrap_or("").trim(), 16).map_err(|_| CloudError::Network("bad chunk size".into()))?;
        b = &b[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        if b.len() < size + 2 {
            return Err(CloudError::Network("short chunk".into()));
        }
        out.extend_from_slice(&b[..size]);
        b = &b[size + 2..];
    }
}

// ---- WinHTTP -----------------------------------------------------------------------------------

#[cfg(windows)]
pub mod winhttp {
    use super::*;
    use std::ffi::c_void;
    use windows_sys::Win32::Networking::WinHttp::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle came from a WinHttp* open call and is closed exactly once.
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    /// WinHTTP session. TLS 1.2 and 1.3 only; certificates are checked against the system store.
    pub struct WinHttpClient {
        session: Handle,
    }

    // SAFETY: WinHTTP session handles may be used from any thread.
    unsafe impl Send for WinHttpClient {}
    unsafe impl Sync for WinHttpClient {}

    impl WinHttpClient {
        pub fn new() -> Self {
            let ua = w("NoteSys/1.0");
            // SAFETY: valid NUL-terminated UTF-16 string; null proxy arguments are allowed for automatic proxy.
            let h = unsafe { WinHttpOpen(ua.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0) };
            if !h.is_null() {
                let protocols: u32 = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | 0x2000; // TLS 1.2 | TLS 1.3
                // SAFETY: `h` is a valid session handle; the option takes a DWORD.
                unsafe { WinHttpSetOption(h, WINHTTP_OPTION_SECURE_PROTOCOLS, &protocols as *const u32 as *const c_void, 4) };
            }
            Self { session: Handle(h) }
        }
    }

    impl Default for WinHttpClient {
        fn default() -> Self {
            Self::new()
        }
    }

    impl HttpClient for WinHttpClient {
        fn send(&self, req: &HttpRequest) -> Result<HttpResponse> {
            if self.session.0.is_null() {
                return Err(CloudError::Network("WinHTTP could not start".into()));
            }
            let (https, host, port, path) = split_url(&req.url)?;
            let whost = w(&host);
            // SAFETY: valid session handle and NUL-terminated host name.
            let conn = Handle(unsafe { WinHttpConnect(self.session.0, whost.as_ptr(), port, 0) });
            if conn.0.is_null() {
                return Err(CloudError::Network(format!("cannot connect to {host}")));
            }
            let wmethod = w(&req.method);
            let wpath = w(&path);
            let flags = if https { WINHTTP_FLAG_SECURE } else { 0 };
            // SAFETY: valid connection handle and NUL-terminated strings; null version/referrer/accept types are the documented defaults.
            let r = Handle(unsafe { WinHttpOpenRequest(conn.0, wmethod.as_ptr(), wpath.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), flags) });
            if r.0.is_null() {
                return Err(CloudError::Network("cannot open the request".into()));
            }
            // Redirects are followed by `Following`, which keeps secrets away from other sites.
            let off: u32 = WINHTTP_DISABLE_REDIRECTS;
            // SAFETY: valid request handle; the option takes a pointer to a 4-byte flag value.
            unsafe { WinHttpSetOption(r.0, WINHTTP_OPTION_DISABLE_FEATURE, &off as *const u32 as *const c_void, 4) };
            let ms = (req.timeout_secs.max(1) * 1000) as i32;
            // SAFETY: valid request handle.
            unsafe { WinHttpSetTimeouts(r.0, ms, ms, ms, ms) };
            let mut hdr = String::new();
            for (k, v) in &req.headers {
                hdr.push_str(&format!("{k}: {v}\r\n"));
            }
            let whdr: Vec<u16> = hdr.encode_utf16().collect();
            super::reject_crlf("method", &req.method)?;
            for (k, v) in &req.headers {
                super::reject_crlf("header name", k)?;
                super::reject_crlf("header value", v)?;
            }
            let body_ptr = if req.body.is_empty() { std::ptr::null() } else { req.body.as_ptr() as *const c_void };
            // SAFETY: header buffer and body outlive the call; lengths are those of the buffers.
            let sent = unsafe {
                WinHttpSendRequest(r.0, if whdr.is_empty() { std::ptr::null() } else { whdr.as_ptr() }, whdr.len() as u32, body_ptr, req.body.len() as u32, req.body.len() as u32, 0)
            };
            if sent == 0 {
                return Err(CloudError::Network(format!("send failed (error {})", last_error())));
            }
            // SAFETY: valid request handle.
            if unsafe { WinHttpReceiveResponse(r.0, std::ptr::null_mut()) } == 0 {
                return Err(CloudError::Network(format!("no answer (error {})", last_error())));
            }
            let mut status: u32 = 0;
            let mut size = 4u32;
            // SAFETY: the output buffer is a DWORD, as WINHTTP_QUERY_FLAG_NUMBER requires.
            unsafe { WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut status as *mut u32 as *mut c_void, &mut size, std::ptr::null_mut()) };
            // Raw headers: first call reports the size, second fills the buffer.
            let mut hsize = 0u32;
            // SAFETY: size query with a null buffer.
            unsafe { WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, std::ptr::null(), std::ptr::null_mut(), &mut hsize, std::ptr::null_mut()) };
            let mut headers = Vec::new();
            if hsize > 0 {
                let mut buf = vec![0u16; hsize as usize / 2 + 1];
                // SAFETY: `buf` holds at least `hsize` bytes.
                if unsafe { WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, std::ptr::null(), buf.as_mut_ptr() as *mut c_void, &mut hsize, std::ptr::null_mut()) } != 0 {
                    let text = String::from_utf16_lossy(&buf[..(hsize as usize / 2).min(buf.len())]);
                    headers = text.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
                }
            }
            let mut body = Vec::new();
            loop {
                let mut avail = 0u32;
                // SAFETY: valid request handle and a DWORD out parameter.
                if unsafe { WinHttpQueryDataAvailable(r.0, &mut avail) } == 0 || avail == 0 {
                    break;
                }
                if body.len().saturating_add(avail as usize) > super::MAX_HTTP_RESPONSE_BYTES {
                    return Err(CloudError::Network("HTTP response exceeded 256 MiB safety limit".into()));
                }
                let mut chunk = vec![0u8; avail as usize];
                let mut read = 0u32;
                // SAFETY: `chunk` has `avail` writable bytes.
                if unsafe { WinHttpReadData(r.0, chunk.as_mut_ptr() as *mut c_void, avail, &mut read) } == 0 || read == 0 {
                    break;
                }
                body.extend_from_slice(&chunk[..read as usize]);
            }
            Ok(HttpResponse { status: status as u16, headers, body })
        }
    }

    fn last_error() -> u32 {
        // SAFETY: GetLastError has no preconditions.
        unsafe { windows_sys::Win32::Foundation::GetLastError() }
    }
}

#[cfg(test)]
pub mod testserver {
    //! A throw-away HTTP server on the loopback interface for tests: it answers each request with
    //! whatever the handler returns and records what it was sent.
    
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone)]
    pub struct Seen {
        pub method: String,
        pub path: String,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    impl Seen {
        pub fn header(&self, name: &str) -> Option<&str> {
            self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
        }
    }

    pub type Handler = dyn Fn(&Seen) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync;

    pub struct Server {
        pub base: String,
        pub log: Arc<Mutex<Vec<Seen>>>,
    }

    impl Server {
        pub fn start(handler: impl Fn(&Seen) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync + 'static) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
            let log: Arc<Mutex<Vec<Seen>>> = Arc::default();
            let l2 = log.clone();
            let handler: Arc<Handler> = Arc::new(handler);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut s) = stream else { continue };
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 8192];
                    let (head_end, clen) = loop {
                        let n = s.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            break (None, 0);
                        }
                        raw.extend_from_slice(&buf[..n]);
                        if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw[..p]).to_ascii_lowercase();
                            let cl = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                            break (Some(p + 4), cl);
                        }
                    };
                    let Some(he) = head_end else { continue };
                    while raw.len() < he + clen {
                        let n = s.read(&mut buf).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buf[..n]);
                    }
                    let head = String::from_utf8_lossy(&raw[..he - 4]).into_owned();
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("");
                    let mut parts = first.split_whitespace();
                    let seen = Seen {
                        method: parts.next().unwrap_or("").to_string(),
                        path: parts.next().unwrap_or("").to_string(),
                        headers: lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect(),
                        body: raw[he..(he + clen).min(raw.len())].to_vec(),
                    };
                    let (status, headers, body) = handler(&seen);
                    l2.lock().unwrap().push(seen);
                    let mut out = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                    for (k, v) in headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    let _ = s.write_all(out.as_bytes());
                    let _ = s.write_all(&body);
                }
            });
            Server { base, log }
        }

        pub fn requests(&self) -> Vec<Seen> {
            self.log.lock().unwrap().clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testserver::Server;
    use super::*;

    #[test]
    fn urls_are_split_into_parts() {
        assert_eq!(split_url("https://a.example/x/y?z=1").unwrap(), (true, "a.example".into(), 443, "/x/y?z=1".into()));
        assert_eq!(split_url("http://127.0.0.1:8080").unwrap(), (false, "127.0.0.1".into(), 8080, "/".into()));
        assert_eq!(split_url("http://[::1]:11434/v1/chat").unwrap(), (false, "::1".into(), 11434, "/v1/chat".into()));
        assert_eq!(split_url("https://[::1]/v1").unwrap(), (true, "::1".into(), 443, "/v1".into()));
        assert_eq!(split_url("http://h?q=1").unwrap().3, "/?q=1");
        assert!(split_url("ftp://x").is_err());
        assert!(split_url("http://[::1:8080/").is_err());
    }

    #[test]
    fn the_plain_client_sends_and_reads_a_request() {
        let srv = Server::start(|r| (201, vec![("X-Echo".into(), r.method.clone())], format!("path={}", r.path).into_bytes()));
        let resp = PlainClient.send(&HttpRequest::new("POST", format!("{}/a/b?c=1", srv.base)).bearer("tok").json(&serde_json::json!({"k": 1}))).unwrap();
        assert_eq!(resp.status, 201);
        assert_eq!(resp.text(), "path=/a/b?c=1");
        assert_eq!(resp.header("x-echo"), Some("POST"));
        let seen = &srv.requests()[0];
        assert_eq!(seen.header("authorization"), Some("Bearer tok"));
        assert_eq!(seen.body, br#"{"k":1}"#);
    }

    #[test]
    fn redirects_are_followed_and_errors_are_classified() {
        let srv = Server::start(|r| match r.path.as_str() {
            "/old" => (302, vec![("Location".into(), "/new".into())], vec![]),
            "/new" => (200, vec![], b"moved".to_vec()),
            "/denied" => (401, vec![], b"no".to_vec()),
            "/stale" => (412, vec![], vec![]),
            _ => (500, vec![], b"boom".to_vec()),
        });
        let get = |p: &str| Following(PlainClient).send(&HttpRequest::get(format!("{}{p}", srv.base))).unwrap().checked();
        assert_eq!(get("/old").unwrap().text(), "moved");
        assert!(matches!(get("/denied"), Err(CloudError::Auth(_))));
        assert_eq!(get("/stale").unwrap_err(), CloudError::Conflict);
        assert!(matches!(get("/x"), Err(CloudError::Http { status: 500, .. })));
    }

    #[test]
    fn redirects_to_another_site_do_not_carry_secrets_and_never_downgrade() {
        // Two servers on different ports are two different sites.
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
        let s2 = seen.clone();
        let other = Server::start(move |r| {
            s2.lock().unwrap().push((r.path.clone(), format!("{}|{}|{}", r.header("authorization").unwrap_or(""), r.header("x-api-key").unwrap_or(""), r.header("x-keep").unwrap_or(""))));
            (200, vec![], b"there".to_vec())
        });
        let target = format!("{}/landed", other.base);
        let s3 = seen.clone();
        let first = Server::start(move |r| {
            s3.lock().unwrap().push((r.path.clone(), r.header("authorization").unwrap_or("").to_string()));
            match r.path.as_str() {
                "/away" => (302, vec![("Location".into(), target.clone())], vec![]),
                "/same" => (302, vec![("Location".into(), "/here".into())], vec![]),
                _ => (200, vec![], b"here".to_vec()),
            }
        });
        let req = |p: &str| HttpRequest::get(format!("{}{p}", first.base)).bearer("SECRET").header("x-api-key", "K").header("x-keep", "ok");
        // Same site: everything is kept.
        assert_eq!(Following(PlainClient).send(&req("/same")).unwrap().text(), "here");
        assert_eq!(seen.lock().unwrap().last().unwrap(), &("/here".to_string(), "Bearer SECRET".to_string()));
        // Another site: the key, the token and the cookie-like headers are dropped, the harmless header stays.
        seen.lock().unwrap().clear();
        assert_eq!(Following(PlainClient).send(&req("/away")).unwrap().text(), "there");
        assert_eq!(seen.lock().unwrap().last().unwrap(), &("/landed".to_string(), "||ok".to_string()));
    }

    #[test]
    fn location_headers_resolve_like_a_browser_would_and_secret_names_are_recognised() {
        assert_eq!(resolve_location("http://h:81/a/b?q=1", "/x").unwrap(), "http://h:81/x");
        assert_eq!(resolve_location("http://h/a/b?q=1", "c").unwrap(), "http://h/a/c");
        assert_eq!(resolve_location("https://h/a", "//o/z").unwrap(), "https://o/z");
        assert_eq!(resolve_location("http://[::1]:8/a", "/b").unwrap(), "http://[::1]:8/b");
        assert_eq!(resolve_location("http://h/a", "https://o/").unwrap(), "https://o/");
        assert!(resolve_location("http://h/a", "").is_err());
        for h in ["Authorization", "Cookie", "x-api-key", "X-Goog-Api-Key", "Proxy-Authorization", "X-Auth-Token"] {
            assert!(is_secret_header(h), "{h}");
        }
        for h in ["Content-Type", "Accept", "User-Agent"] {
            assert!(!is_secret_header(h), "{h}");
        }
    }

    #[test]
    fn https_is_refused_instead_of_sent_in_the_clear() {
        let e = PlainClient.send(&HttpRequest::get("https://example.com/")).unwrap_err();
        assert!(matches!(e, CloudError::Unsupported(_)), "{e:?}");
    }

    #[test]
    fn chunked_bodies_are_reassembled() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        assert_eq!(parse_response(raw).unwrap().text(), "hello world");
    }

    #[test]
    fn gzip_and_deflate_responses_are_decompressed_and_rate_limits_retry() {
        use flate2::write::{GzEncoder, ZlibEncoder};
        use flate2::Compression;
        use std::io::Write;

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(b"{\"ok\":true}").unwrap();
        let gz_bytes = gz.finish().unwrap();

        let mut zl = ZlibEncoder::new(Vec::new(), Compression::default());
        zl.write_all(b"deflated-payload").unwrap();
        let zl_bytes = zl.finish().unwrap();

        let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let att_c = attempts.clone();
        let srv = Server::start(move |r| match r.path.as_str() {
            "/gz" => {
                assert!(r.header("accept-encoding").unwrap_or("").contains("gzip"));
                (200, vec![("Content-Encoding".into(), "gzip".into())], gz_bytes.clone())
            }
            "/zl" => (200, vec![("Content-Encoding".into(), "deflate".into())], zl_bytes.clone()),
            "/rl" => {
                if att_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                    (429, vec![("Retry-After".into(), "0".into())], b"slow down".to_vec())
                } else {
                    (200, vec![], b"recovered".to_vec())
                }
            }
            _ => (404, vec![], vec![]),
        });

        let client = Following(PlainClient);
        let r1 = client.send(&HttpRequest::get(format!("{}/gz", srv.base))).unwrap();
        assert_eq!(r1.text(), "{\"ok\":true}");
        let r2 = client.send(&HttpRequest::get(format!("{}/zl", srv.base))).unwrap();
        assert_eq!(r2.text(), "deflated-payload");
        let r3 = client.send(&HttpRequest::get(format!("{}/rl", srv.base))).unwrap();
        assert_eq!(r3.text(), "recovered");
        assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(parse_retry_after(" 2 "), Some(std::time::Duration::from_secs(2)));
        assert_eq!(parse_retry_after("999"), Some(std::time::Duration::from_secs(5)));
    }
}
