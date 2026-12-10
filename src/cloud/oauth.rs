//! OAuth 2.0 authorization-code flow with PKCE (RFC 7636) for desktop apps (RFC 8252): the
//! system browser signs the user in and is sent back to `http://127.0.0.1:<port>/` where this
//! program is listening. No client secret is needed for the code exchange (Google's "desktop"
//! clients may still have one; it can be given and is sent when present).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::http::{HttpClient, HttpRequest};
use super::vault::Vault;
use super::{CloudError, Result, b64url, url_decode, url_encode};

/// Where to sign in and fetch tokens for one service.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub auth_url: String,
    pub token_url: String,
    pub scopes: &'static str,
    /// Extra query parameters on the sign-in address.
    pub extra: &'static [(&'static str, &'static str)],
}

pub fn google_spec() -> ProviderSpec {
    ProviderSpec {
        id: "google",
        name: "Google Drive",
        auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
        token_url: "https://oauth2.googleapis.com/token".into(),
        // Only files this app created: the narrowest Drive scope that can do the job.
        scopes: "https://www.googleapis.com/auth/drive.file",
        extra: &[("access_type", "offline"), ("prompt", "consent")],
    }
}

pub fn microsoft_spec() -> ProviderSpec {
    ProviderSpec {
        id: "onedrive",
        name: "OneDrive",
        auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize".into(),
        token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token".into(),
        scopes: "Files.ReadWrite offline_access",
        extra: &[],
    }
}

/// The app registration made by whoever distributes NoteSys (or the user).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OAuthApp {
    pub client_id: String,
    #[serde(default)]
    pub client_secret: Option<String>,
}

impl std::fmt::Debug for OAuthApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "OAuthApp(client_id={:?}, has_secret={})",
            self.client_id,
            self.client_secret.as_deref().is_some_and(|s| !s.is_empty())
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

/// The S256 challenge for a verifier.
pub fn challenge_for(verifier: &str) -> String {
    b64url(&Sha256::digest(verifier.as_bytes()))
}

/// A fresh verifier (43 URL-safe characters from 32 random bytes) and its challenge.
pub fn new_pkce() -> Pkce {
    let verifier = b64url(&super::random_bytes::<32>());
    let challenge = challenge_for(&verifier);
    Pkce { verifier, challenge }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Token {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Unix seconds.
    pub expires_at: i64,
}

impl Drop for Token {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.access_token.zeroize();
        if let Some(rt) = &mut self.refresh_token {
            rt.zeroize();
        }
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Token(<hidden>, expires_at={})", self.expires_at)
    }
}

impl Token {
    /// Within a minute of running out.
    pub fn needs_refresh(&self, now: i64) -> bool {
        now + 60 >= self.expires_at
    }
}

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The address to open in the browser.
pub fn authorization_url(spec: &ProviderSpec, app: &OAuthApp, redirect_uri: &str, state: &str, challenge: &str) -> String {
    let mut q = vec![
        ("client_id", app.client_id.as_str()),
        ("response_type", "code"),
        ("redirect_uri", redirect_uri),
        ("scope", spec.scopes),
        ("state", state),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ];
    q.extend(spec.extra.iter().copied());
    let qs = q.iter().map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect::<Vec<_>>().join("&");
    format!("{}?{qs}", spec.auth_url)
}

/// A one-shot web server on 127.0.0.1 that receives the redirect.
pub struct Loopback {
    listener: TcpListener,
    pub port: u16,
}

impl Loopback {
    pub fn bind() -> Result<Loopback> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| CloudError::Network(format!("cannot listen for the sign-in: {e}")))?;
        let port = listener.local_addr().map_err(|e| CloudError::Network(e.to_string()))?.port();
        listener.set_nonblocking(true).map_err(|e| CloudError::Network(e.to_string()))?;
        Ok(Loopback { listener, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Wait for the browser to come back; returns the authorization code.
    pub fn wait_for_code(&self, expected_state: &str, timeout: Duration) -> Result<String> {
        let start = Instant::now();
        loop {
            match self.listener.accept() {
                Ok((mut s, _)) => {
                    let _ = s.set_nonblocking(false);
                    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut raw = Vec::with_capacity(2048);
                    let mut tmp = [0u8; 2048];
                    while raw.len() < 16 * 1024 {
                        match s.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(k) => {
                                raw.extend_from_slice(&tmp[..k]);
                                if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    let req = String::from_utf8_lossy(&raw).into_owned();
                    let target = req.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/").to_string();
                    let params = parse_query(target.split_once('?').map(|(_, q)| q).unwrap_or(""));
                    let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                    let (page, result): (String, Result<String>) = if let Some(err) = get("error") {
                        let safe_err = err.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
                        ("Sign-in was cancelled or refused. You can close this tab.".into(), Err(CloudError::Auth(format!("the service refused the sign-in: {safe_err}"))))
                    } else if let Some(code) = get("code") {
                        if get("state").as_deref() != Some(expected_state) {
                            ("This sign-in answer does not belong to NoteSys. You can close this tab.".into(), Err(CloudError::Auth("the sign-in answer had the wrong state (possible forged request)".into())))
                        } else {
                            ("NoteSys is connected. You can close this tab and go back to the app.".into(), Ok(code))
                        }
                    } else {
                        // Favicon requests and the like: answer and keep waiting.
                        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        continue;
                    };
                    let body = format!("<!doctype html><meta charset=utf-8><title>NoteSys</title><body style=\"font-family:sans-serif;margin:3em\"><h2>{page}</h2>");
                    let _ = s.write_all(format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ).as_bytes());
                    return result;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if start.elapsed() > timeout {
                        return Err(CloudError::Auth("the sign-in took too long".into()));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(CloudError::Network(e.to_string())),
            }
        }
    }
}

fn parse_query(q: &str) -> Vec<(String, String)> {
    q.split('&').filter(|p| !p.is_empty()).map(|p| match p.split_once('=') {
        Some((k, v)) => (url_decode(k), url_decode(v)),
        None => (url_decode(p), String::new()),
    }).collect()
}

fn token_from(v: &serde_json::Value, old_refresh: Option<&str>) -> Result<Token> {
    let access = v.get("access_token").and_then(|x| x.as_str()).ok_or_else(|| CloudError::Auth(format!("no access token in the answer: {}", v.get("error_description").or(v.get("error")).and_then(|x| x.as_str()).unwrap_or("unknown error"))))?;
    let expires = v.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(3600);
    Ok(Token {
        access_token: access.to_string(),
        // A refresh answer often omits the refresh token: keep the one we have.
        refresh_token: v.get("refresh_token").and_then(|x| x.as_str()).map(str::to_string).or_else(|| old_refresh.map(str::to_string)),
        expires_at: now_secs() + expires,
    })
}

pub fn exchange_code(http: &dyn HttpClient, spec: &ProviderSpec, app: &OAuthApp, code: &str, verifier: &str, redirect_uri: &str) -> Result<Token> {
    let mut form = vec![("grant_type", "authorization_code"), ("code", code), ("redirect_uri", redirect_uri), ("client_id", app.client_id.as_str()), ("code_verifier", verifier)];
    if let Some(s) = app.client_secret.as_deref().filter(|s| !s.is_empty()) {
        form.push(("client_secret", s));
    }
    let resp = http.send(&HttpRequest::new("POST", spec.token_url.clone()).form(&form))?;
    if !resp.ok() {
        return Err(CloudError::Auth(format!("the code could not be exchanged ({}): {}", resp.status, resp.text().chars().take(200).collect::<String>())));
    }
    token_from(&resp.json()?, None)
}

pub fn refresh(http: &dyn HttpClient, spec: &ProviderSpec, app: &OAuthApp, refresh_token: &str) -> Result<Token> {
    let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", refresh_token), ("client_id", app.client_id.as_str())];
    if let Some(s) = app.client_secret.as_deref().filter(|s| !s.is_empty()) {
        form.push(("client_secret", s));
    }
    let resp = http.send(&HttpRequest::new("POST", spec.token_url.clone()).form(&form))?;
    if !resp.ok() {
        return Err(CloudError::Auth(format!("the sign-in has expired, connect again ({})", resp.status)));
    }
    token_from(&resp.json()?, Some(refresh_token))
}

/// A sign-in in progress: open `url` in the browser, then call [`LoginAttempt::finish`].
pub struct LoginAttempt {
    pub url: String,
    loopback: Loopback,
    pkce: Pkce,
    state: String,
    spec: ProviderSpec,
    app: OAuthApp,
}

pub fn begin_login(spec: &ProviderSpec, app: &OAuthApp) -> Result<LoginAttempt> {
    if app.client_id.trim().is_empty() {
        return Err(CloudError::Unsupported(format!("enter the {} client ID first (see Settings > Cloud)", spec.name)));
    }
    let loopback = Loopback::bind()?;
    let pkce = new_pkce();
    let state = b64url(&super::random_bytes::<16>());
    let url = authorization_url(spec, app, &loopback.redirect_uri(), &state, &pkce.challenge);
    Ok(LoginAttempt { url, loopback, pkce, state, spec: spec.clone(), app: app.clone() })
}

impl LoginAttempt {
    pub fn finish(self, http: &dyn HttpClient, timeout: Duration) -> Result<Token> {
        let code = self.loopback.wait_for_code(&self.state, timeout)?;
        exchange_code(http, &self.spec, &self.app, &code, &self.pkce.verifier, &self.loopback.redirect_uri())
    }
}

/// A signed-in account: hands out a valid access token, refreshing and saving it when needed.
pub struct Session {
    pub spec: ProviderSpec,
    pub app: OAuthApp,
    http: Arc<dyn HttpClient>,
    vault: Arc<Mutex<Vault>>,
    token: Mutex<Option<Token>>,
}

impl Session {
    pub fn vault_key(provider: &str) -> String {
        format!("{provider}/token")
    }

    pub fn new(spec: ProviderSpec, app: OAuthApp, http: Arc<dyn HttpClient>, vault: Arc<Mutex<Vault>>) -> Session {
        let token = vault.lock().ok().and_then(|v| v.get(&Self::vault_key(spec.id)).and_then(|s| serde_json::from_str::<Token>(s).ok()));
        Session { spec, app, http, vault, token: Mutex::new(token) }
    }

    pub fn is_signed_in(&self) -> bool {
        self.token.lock().map(|t| t.is_some()).unwrap_or(false)
    }

    pub fn store(&self, t: Token) -> Result<()> {
        let json = serde_json::to_string(&t).map_err(|e| CloudError::Data(e.to_string()))?;
        self.vault.lock().map_err(|_| CloudError::Data("vault busy".into()))?.set(&Self::vault_key(self.spec.id), &json)?;
        *self.token.lock().map_err(|_| CloudError::Data("token busy".into()))? = Some(t);
        Ok(())
    }

    pub fn sign_out(&self) -> Result<()> {
        // Best-effort token revocation for providers with a standard RFC 7009 revocation endpoint.
        if self.spec.id == "google"
            && let Some(tok) = self.token.lock().ok().and_then(|t| t.clone())
        {
            let rev_tok = tok.refresh_token.as_deref().unwrap_or(&tok.access_token);
            let _ = self.http.send(&HttpRequest::new("POST", "https://oauth2.googleapis.com/revoke").form(&[("token", rev_tok)]));
        }
        self.vault.lock().map_err(|_| CloudError::Data("vault busy".into()))?.remove(&Self::vault_key(self.spec.id))?;
        *self.token.lock().map_err(|_| CloudError::Data("token busy".into()))? = None;
        Ok(())
    }

    /// A token that is good for at least the next minute.
    pub fn access_token(&self) -> Result<String> {
        let current = self.token.lock().map_err(|_| CloudError::Data("token busy".into()))?.clone().ok_or_else(|| CloudError::Auth(format!("not connected to {}", self.spec.name)))?;
        if !current.needs_refresh(now_secs()) {
            return Ok(current.access_token.clone());
        }
        let rt = current.refresh_token.as_deref().ok_or_else(|| CloudError::Auth(format!("the {} sign-in has expired, connect again", self.spec.name)))?;
        let fresh = refresh(self.http.as_ref(), &self.spec, &self.app, rt)?;
        let access = fresh.access_token.clone();
        self.store(fresh)?;
        Ok(access)
    }
}

#[cfg(test)]
mod tests {
    use super::super::http::{PlainClient, testserver::Server};
    use super::*;

    #[test]
    fn the_s256_challenge_matches_the_rfc_7636_example() {
        // RFC 7636 appendix B.
        assert_eq!(challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn a_new_verifier_is_long_enough_and_unique() {
        let (a, b) = (new_pkce(), new_pkce());
        assert!(a.verifier.len() >= 43 && a.verifier.len() <= 128);
        assert_ne!(a.verifier, b.verifier);
        assert_eq!(a.challenge, challenge_for(&a.verifier));
        assert!(a.verifier.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[test]
    fn the_sign_in_address_carries_pkce_and_the_scope() {
        let app = OAuthApp { client_id: "my client".into(), client_secret: None };
        let u = authorization_url(&google_spec(), &app, "http://127.0.0.1:5000/", "st", "chal");
        assert!(u.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        for part in ["client_id=my%20client", "response_type=code", "redirect_uri=http%3A%2F%2F127.0.0.1%3A5000%2F", "code_challenge=chal", "code_challenge_method=S256", "state=st", "access_type=offline", "scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file"] {
            assert!(u.contains(part), "{part} missing from {u}");
        }
        let m = authorization_url(&microsoft_spec(), &app, "http://127.0.0.1:5000/", "st", "chal");
        assert!(m.contains("scope=Files.ReadWrite%20offline_access"), "{m}");
    }

    fn browser_returns(port: u16, query: &str) {
        let q = query.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let _ = s.write_all(format!("GET /?{q} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes());
            let mut sink = Vec::new();
            let _ = s.read_to_end(&mut sink);
        });
    }

    #[test]
    fn the_loopback_receives_the_code_and_rejects_a_forged_state() {
        let lb = Loopback::bind().unwrap();
        browser_returns(lb.port, "code=abc%2F123&state=good");
        assert_eq!(lb.wait_for_code("good", Duration::from_secs(5)).unwrap(), "abc/123");
        let lb = Loopback::bind().unwrap();
        browser_returns(lb.port, "code=abc&state=evil");
        assert!(matches!(lb.wait_for_code("good", Duration::from_secs(5)), Err(CloudError::Auth(_))));
        let lb = Loopback::bind().unwrap();
        browser_returns(lb.port, "error=access_denied");
        assert!(matches!(lb.wait_for_code("good", Duration::from_secs(5)), Err(CloudError::Auth(_))));
        let lb = Loopback::bind().unwrap();
        assert!(lb.wait_for_code("x", Duration::from_millis(200)).is_err(), "must time out");
    }

    #[test]
    fn a_full_sign_in_exchanges_the_code_with_the_verifier() {
        let srv = Server::start(|r| {
            let body = String::from_utf8_lossy(&r.body).into_owned();
            if body.contains("grant_type=authorization_code") && body.contains("code=thecode") && body.contains("code_verifier=") {
                (200, vec![], br#"{"access_token":"A1","refresh_token":"R1","expires_in":3600}"#.to_vec())
            } else {
                (400, vec![], br#"{"error":"invalid_grant"}"#.to_vec())
            }
        });
        let spec = ProviderSpec { token_url: format!("{}/token", srv.base), ..google_spec() };
        let app = OAuthApp { client_id: "cid".into(), client_secret: Some("sec".into()) };
        let attempt = begin_login(&spec, &app).unwrap();
        let state = attempt.state.clone();
        browser_returns(attempt.loopback.port, &format!("code=thecode&state={state}"));
        let t = attempt.finish(&PlainClient, Duration::from_secs(5)).unwrap();
        assert_eq!(t.access_token, "A1");
        assert_eq!(t.refresh_token.as_deref(), Some("R1"));
        let sent = String::from_utf8_lossy(&srv.requests()[0].body).into_owned();
        assert!(sent.contains("client_secret=sec") && sent.contains("client_id=cid"), "{sent}");
        assert!(begin_login(&spec, &OAuthApp::default()).is_err(), "no client id, no sign-in");
    }

    #[test]
    fn an_expired_token_is_refreshed_and_saved_in_the_vault() {
        let srv = Server::start(|r| {
            if String::from_utf8_lossy(&r.body).contains("refresh_token=R1") {
                (200, vec![], br#"{"access_token":"A2","expires_in":3600}"#.to_vec())
            } else {
                (400, vec![], b"{}".to_vec())
            }
        });
        let spec = ProviderSpec { token_url: format!("{}/token", srv.base), ..microsoft_spec() };
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(Mutex::new(Vault::open(dir.path()).unwrap()));
        let s = Session::new(spec.clone(), OAuthApp { client_id: "c".into(), client_secret: None }, Arc::new(PlainClient), vault.clone());
        assert!(!s.is_signed_in());
        assert!(s.access_token().is_err());
        s.store(Token { access_token: "old".into(), refresh_token: Some("R1".into()), expires_at: now_secs() - 10 }).unwrap();
        assert_eq!(s.access_token().unwrap(), "A2");
        // The refresh answer had no refresh token: the old one is kept, and the new token is in the vault.
        let saved: Token = serde_json::from_str(vault.lock().unwrap().get("onedrive/token").unwrap()).unwrap();
        assert_eq!(saved.access_token, "A2");
        assert_eq!(saved.refresh_token.as_deref(), Some("R1"));
        // A fresh Session on the same vault is signed in without a new login.
        let s2 = Session::new(spec, OAuthApp::default(), Arc::new(PlainClient), vault);
        assert!(s2.is_signed_in());
        assert_eq!(s2.access_token().unwrap(), "A2");
        assert_eq!(srv.requests().len(), 1, "a valid token must not trigger another refresh");
        s2.sign_out().unwrap();
        assert!(!s2.is_signed_in());
    }

    #[test]
    fn tokens_never_print_their_secrets() {
        let t = Token { access_token: "secret-access".into(), refresh_token: Some("secret-refresh".into()), expires_at: 5 };
        let shown = format!("{t:?}");
        assert!(!shown.contains("secret"), "{shown}");
    }
}
