//! Cloud and document-management sync (Phase 2E).
//!
//! * [`http`]: a blocking HTTP client. On Windows it is WinHTTP (system TLS and proxy settings);
//!   elsewhere plain `http://` only, which is what the loopback test servers use.
//! * [`vault`]: encrypted credential store (DPAPI on Windows, an on-disk key elsewhere).
//! * [`oauth`]: PKCE OAuth 2.0 with a loopback redirect, token exchange and refresh.
//! * [`provider`]: Google Drive, OneDrive, WebDAV (email + password) and a plain folder (iCloud Drive).
//! * [`merge`]: three-way merge of two edited copies of a notebook.
//! * [`sync`]: decides what to do with a notebook (upload, download, merge) and does it.
//! * [`trash`]: 30-day recovery for deleted notebooks.
//! * [`localindex`]: recents, pins, monitored folders and tags that live on this computer.

pub mod autosync;
pub mod cloudkit;
pub mod gate;
pub mod http;
pub mod localindex;
pub mod manager;
pub mod merge;
pub mod oauth;
pub mod provider;
pub mod services;
pub mod sync;
pub mod trash;
pub mod tasks_seal;
pub mod vault;

use std::fmt;

/// Anything that can go wrong talking to a cloud service.
#[derive(Debug, Clone, PartialEq)]
pub enum CloudError {
    /// No network, TLS failure, timeout.
    Network(String),
    /// The service answered with an error status.
    Http { status: u16, body: String },
    /// Not signed in, or the sign-in no longer works.
    Auth(String),
    /// The remote copy changed while we were uploading (precondition failed).
    Conflict,
    /// The provider is missing a setting or cannot do this.
    Unsupported(String),
    /// Something unreadable came back, or a local file problem.
    Data(String),
}

impl fmt::Display for CloudError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CloudError::Network(m) => write!(f, "network error: {m}"),
            CloudError::Http { status, body } => write!(f, "server answered {status}: {}", body.chars().take(200).collect::<String>()),
            CloudError::Auth(m) => write!(f, "sign-in problem: {m}"),
            CloudError::Conflict => write!(f, "the cloud copy changed meanwhile"),
            CloudError::Unsupported(m) => write!(f, "not supported: {m}"),
            CloudError::Data(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for CloudError {}

pub type Result<T> = std::result::Result<T, CloudError>;

/// URL-safe base64 without padding (RFC 4648 section 5), as PKCE needs.
pub fn b64url(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        if c.len() > 1 {
            out.push(T[(n >> 6) as usize & 63] as char);
        }
        if c.len() > 2 {
            out.push(T[n as usize & 63] as char);
        }
    }
    out
}

/// Standard base64 with padding (HTTP Basic authentication).
pub fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Percent-encode everything except unreserved characters (RFC 3986).
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-encode a path, keeping the slashes.
pub fn url_encode_path(s: &str) -> String {
    s.split('/').map(url_encode).collect::<Vec<_>>().join("/")
}

pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Random bytes from the operating system.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("operating system random source");
    b
}

/// Where the cloud settings, vault and caches live.
pub fn cloud_dir() -> std::path::PathBuf {
    let d = crate::model::archive::app_data_dir().join("cloud");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_variants_match_the_rfc_vectors() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64url(&[0xfb, 0xff, 0xfe]), "-__-");
        assert_eq!(b64url(b"fo"), "Zm8");
        assert_eq!(b64("user:pa55".as_bytes()), "dXNlcjpwYTU1");
    }

    #[test]
    fn url_encoding_round_trips() {
        assert_eq!(url_encode("a b/c?d=é"), "a%20b%2Fc%3Fd%3D%C3%A9");
        assert_eq!(url_encode_path("NoteSys/my note.notes"), "NoteSys/my%20note.notes");
        assert_eq!(url_decode("a%20b%2Fc%3Fd%3D%C3%A9"), "a b/c?d=é");
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(url_decode("a+b"), "a b");
    }
}


#[cfg(test)]
mod url_decode_utf8_tests {
    use super::*;

    #[test]
    fn url_decode_never_panics_on_non_ascii_after_percent() {
        assert_eq!(url_decode("%€abc"), "%€abc");
        assert_eq!(url_decode("%äö"), "%äö");
        assert_eq!(url_decode("hello%20world+1"), "hello world 1");
    }
}
