//! The services notebooks can be kept in. Every provider works in one folder called `NoteSys` and
//! sees `.notes` files there; a file's `rev` is whatever the service uses to tell versions apart
//! (Drive: MD5, OneDrive and WebDAV: ETag, a plain folder: size and time).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::http::{HttpClient, HttpRequest, HttpResponse};
use super::oauth::Session;
use super::{CloudError, Result, b64, url_encode, url_encode_path};

pub const FOLDER: &str = "NoteSys";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub modified: DateTime<Utc>,
    /// Version marker: unchanged rev, unchanged content.
    pub rev: String,
}

pub trait CloudProvider: Send + Sync {
    fn id(&self) -> &'static str;
    /// The `.notes` files in the NoteSys folder.
    fn list(&self) -> Result<Vec<RemoteFile>>;
    fn download(&self, file: &RemoteFile) -> Result<Vec<u8>>;
    /// Store `data` as `name`. With `existing` it replaces that file, and fails with
    /// [`CloudError::Conflict`] if the cloud copy is no longer the one given.
    fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile>;
    /// Move to the service's own trash (recoverable there).
    fn trash(&self, file: &RemoteFile) -> Result<()>;
    /// A link anyone can open to read the file.
    fn share_link(&self, file: &RemoteFile) -> Result<String>;
}

fn parse_time(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&Utc)).or_else(|_| DateTime::parse_from_rfc2822(s).map(|d| d.with_timezone(&Utc))).unwrap_or_else(|_| Utc::now())
}

fn is_notes(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with(".notes") || l.ends_with(".notesysnote")
}

// ---- Google Drive ----------------------------------------------------------------------------

pub struct GoogleDrive {
    session: Arc<Session>,
    http: Arc<dyn HttpClient>,
    base: String,
    folder: Mutex<Option<String>>,
    list_cache: Mutex<Option<(String, Vec<RemoteFile>)>>,
}

impl GoogleDrive {
    pub fn new(session: Arc<Session>, http: Arc<dyn HttpClient>) -> Self {
        Self::with_base(session, http, "https://www.googleapis.com")
    }
    pub fn with_base(session: Arc<Session>, http: Arc<dyn HttpClient>, base: &str) -> Self {
        Self { session, http, base: base.trim_end_matches('/').to_string(), folder: Mutex::new(None), list_cache: Mutex::new(None) }
    }

    fn call(&self, req: HttpRequest) -> Result<HttpResponse> {
        let tok = self.session.access_token()?;
        self.http.send(&req.bearer(&tok))?.checked()
    }

    fn file_from(v: &Value) -> Option<RemoteFile> {
        Some(RemoteFile {
            id: v.get("id")?.as_str()?.to_string(),
            name: v.get("name")?.as_str()?.to_string(),
            size: v.get("size").and_then(|s| s.as_str()).and_then(|s| s.parse().ok()).unwrap_or(0),
            modified: parse_time(v.get("modifiedTime").and_then(|s| s.as_str()).unwrap_or("")),
            rev: v.get("md5Checksum").and_then(|s| s.as_str()).map(str::to_string).unwrap_or_else(|| v.get("modifiedTime").and_then(|s| s.as_str()).unwrap_or("").to_string()),
        })
    }

    const FIELDS: &'static str = "id,name,size,modifiedTime,md5Checksum";

    fn folder_id(&self, create: bool) -> Result<Option<String>> {
        if let Some(id) = self.folder.lock().map_err(|_| CloudError::Data("busy".into()))?.clone() {
            return Ok(Some(id));
        }
        let q = format!("name='{FOLDER}' and mimeType='application/vnd.google-apps.folder' and trashed=false and 'root' in parents");
        let r = self.call(HttpRequest::get(format!("{}/drive/v3/files?q={}&fields=files(id)&spaces=drive", self.base, url_encode(&q))))?.json()?;
        let found = r.get("files").and_then(|f| f.as_array()).and_then(|a| a.first()).and_then(|f| f.get("id")).and_then(|i| i.as_str()).map(str::to_string);
        let id = match found {
            Some(id) => Some(id),
            None if create => {
                let r = self.call(HttpRequest::new("POST", format!("{}/drive/v3/files?fields=id", self.base)).json(&json!({"name": FOLDER, "mimeType": "application/vnd.google-apps.folder"})))?.json()?;
                r.get("id").and_then(|i| i.as_str()).map(str::to_string)
            }
            None => None,
        };
        *self.folder.lock().map_err(|_| CloudError::Data("busy".into()))? = id.clone();
        Ok(id)
    }
}

impl CloudProvider for GoogleDrive {
    fn id(&self) -> &'static str {
        "google"
    }

    fn list(&self) -> Result<Vec<RemoteFile>> {
        let Some(folder) = self.folder_id(false)? else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        let mut page: Option<String> = None;
        let cached_etag = self.list_cache.lock().ok().and_then(|g| g.as_ref().map(|(e, _)| e.clone()));
        loop {
            let q = format!("'{folder}' in parents and trashed=false");
            let mut url = format!("{}/drive/v3/files?q={}&fields=nextPageToken,files({})&pageSize=1000", self.base, url_encode(&q), Self::FIELDS);
            if let Some(p) = &page {
                url.push_str(&format!("&pageToken={}", url_encode(p)));
            }
            let mut req = HttpRequest::get(url);
            if page.is_none()
                && let Some(etag) = &cached_etag
            {
                req = req.header("If-None-Match", etag.clone());
            }
            let tok = self.session.access_token()?;
            let resp = self.http.send(&req.bearer(&tok))?;
            if page.is_none() && resp.status == 304
                && let Some((_, cached)) = self.list_cache.lock().ok().and_then(|g| g.clone())
            {
                return Ok(cached);
            }
            let resp = resp.checked()?;
            let resp_etag = resp.header("ETag").map(str::to_string);
            let r = resp.json()?;
            out.extend(r.get("files").and_then(|f| f.as_array()).into_iter().flatten().filter_map(Self::file_from).filter(|f| is_notes(&f.name)));
            let is_first_page = page.is_none();
            page = r.get("nextPageToken").and_then(|p| p.as_str()).map(str::to_string);
            if page.is_none() {
                if is_first_page
                    && let Some(etag) = resp_etag
                    && let Ok(mut g) = self.list_cache.lock()
                {
                    *g = Some((etag, out.clone()));
                }
                return Ok(out);
            }
        }
    }

    fn download(&self, f: &RemoteFile) -> Result<Vec<u8>> {
        Ok(self.call(HttpRequest::get(format!("{}/drive/v3/files/{}?alt=media", self.base, url_encode(&f.id))))?.body)
    }

    fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile> {
        if let Ok(mut g) = self.list_cache.lock() {
            *g = None;
        }
        if let Some(e) = existing {
            // Drive has no "only if unchanged" header for content: compare first.
            let now = self.call(HttpRequest::get(format!("{}/drive/v3/files/{}?fields={}", self.base, url_encode(&e.id), Self::FIELDS)))?.json()?;
            if Self::file_from(&now).map(|f| f.rev) != Some(e.rev.clone()) {
                return Err(CloudError::Conflict);
            }
            let r = self.call(HttpRequest::new("PATCH", format!("{}/upload/drive/v3/files/{}?uploadType=media&fields={}", self.base, url_encode(&e.id), Self::FIELDS)).header("Content-Type", "application/octet-stream").body(data.to_vec()))?.json()?;
            return Self::file_from(&r).ok_or_else(|| CloudError::Data("unexpected Drive answer".into()));
        }
        let folder = self.folder_id(true)?.ok_or_else(|| CloudError::Data("could not create the NoteSys folder".into()))?;
        let boundary = format!("ns{}", super::b64url(&super::random_bytes::<12>()));
        let meta = serde_json::to_string(&json!({"name": name, "parents": [folder]})).unwrap_or_default();
        let mut body = format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());
        let r = self.call(HttpRequest::new("POST", format!("{}/upload/drive/v3/files?uploadType=multipart&fields={}", self.base, Self::FIELDS)).header("Content-Type", format!("multipart/related; boundary={boundary}")).body(body))?.json()?;
        Self::file_from(&r).ok_or_else(|| CloudError::Data("unexpected Drive answer".into()))
    }

    fn trash(&self, f: &RemoteFile) -> Result<()> {
        if let Ok(mut g) = self.list_cache.lock() {
            *g = None;
        }
        self.call(HttpRequest::new("PATCH", format!("{}/drive/v3/files/{}", self.base, url_encode(&f.id))).json(&json!({"trashed": true})))?;
        Ok(())
    }

    fn share_link(&self, f: &RemoteFile) -> Result<String> {
        self.call(HttpRequest::new("POST", format!("{}/drive/v3/files/{}/permissions", self.base, url_encode(&f.id))).json(&json!({"role": "reader", "type": "anyone"})))?;
        let r = self.call(HttpRequest::get(format!("{}/drive/v3/files/{}?fields=webViewLink", self.base, url_encode(&f.id))))?.json()?;
        r.get("webViewLink").and_then(|l| l.as_str()).map(str::to_string).ok_or_else(|| CloudError::Data("Drive gave no link".into()))
    }
}

// ---- OneDrive (Microsoft Graph) ---------------------------------------------------------------

pub struct OneDrive {
    session: Arc<Session>,
    http: Arc<dyn HttpClient>,
    base: String,
    list_cache: Mutex<Option<(String, Vec<RemoteFile>)>>,
}

impl OneDrive {
    /// Largest file sent in one request (Graph's limit for simple upload is 4 MB).
    const SIMPLE_LIMIT: usize = 4_000_000;
    /// A multiple of 320 KiB, as upload sessions require.
    const CHUNK: usize = 320 * 1024 * 10;

    pub fn new(session: Arc<Session>, http: Arc<dyn HttpClient>) -> Self {
        Self::with_base(session, http, "https://graph.microsoft.com/v1.0")
    }
    pub fn with_base(session: Arc<Session>, http: Arc<dyn HttpClient>, base: &str) -> Self {
        Self { session, http, base: base.trim_end_matches('/').to_string(), list_cache: Mutex::new(None) }
    }

    fn call(&self, req: HttpRequest) -> Result<HttpResponse> {
        let tok = self.session.access_token()?;
        self.http.send(&req.bearer(&tok))?.checked()
    }

    fn file_from(v: &Value) -> Option<RemoteFile> {
        if v.get("folder").is_some() {
            return None;
        }
        Some(RemoteFile {
            id: v.get("id")?.as_str()?.to_string(),
            name: v.get("name")?.as_str()?.to_string(),
            size: v.get("size").and_then(|s| s.as_u64()).unwrap_or(0),
            modified: parse_time(v.get("lastModifiedDateTime").and_then(|s| s.as_str()).unwrap_or("")),
            rev: v.get("eTag").and_then(|s| s.as_str()).unwrap_or("").to_string(),
        })
    }

    fn item_path(name: &str) -> String {
        format!("/me/drive/root:/{FOLDER}/{}", url_encode_path(name))
    }
}

impl CloudProvider for OneDrive {
    fn id(&self) -> &'static str {
        "onedrive"
    }

    fn list(&self) -> Result<Vec<RemoteFile>> {
        let mut out = Vec::new();
        let mut url = format!("{}/me/drive/root:/{FOLDER}:/children?$select=id,name,size,lastModifiedDateTime,eTag,folder&$top=999", self.base);
        let cached_etag = self.list_cache.lock().ok().and_then(|g| g.as_ref().map(|(e, _)| e.clone()));
        let mut first_page = true;
        loop {
            let tok = self.session.access_token()?;
            let mut req = HttpRequest::get(url.clone()).bearer(&tok);
            if first_page
                && let Some(etag) = &cached_etag
            {
                req = req.header("If-None-Match", etag.clone());
            }
            let resp = self.http.send(&req)?;
            if resp.status == 404 {
                return Ok(out); // nothing has been uploaded yet
            }
            if first_page && resp.status == 304
                && let Some((_, cached)) = self.list_cache.lock().ok().and_then(|g| g.clone())
            {
                return Ok(cached);
            }
            let resp = resp.checked()?;
            let resp_etag = resp.header("ETag").map(str::to_string);
            let v = resp.json()?;
            out.extend(v.get("value").and_then(|a| a.as_array()).into_iter().flatten().filter_map(Self::file_from).filter(|f| is_notes(&f.name)));
            match v.get("@odata.nextLink").and_then(|n| n.as_str()) {
                Some(n) => {
                    first_page = false;
                    url = n.to_string();
                }
                None => {
                    if first_page
                        && let Some(etag) = resp_etag
                        && let Ok(mut g) = self.list_cache.lock()
                    {
                        *g = Some((etag, out.clone()));
                    }
                    return Ok(out);
                }
            }
        }
    }

    fn download(&self, f: &RemoteFile) -> Result<Vec<u8>> {
        // The item carries a short-lived pre-authorised download address; using it avoids sending
        // the access token to whatever host the redirect would lead to.
        let item = self.call(HttpRequest::get(format!("{}/me/drive/items/{}", self.base, url_encode(&f.id))))?.json()?;
        if let Some(u) = item.get("@microsoft.graph.downloadUrl").and_then(|u| u.as_str()) {
            return Ok(self.http.send(&HttpRequest::get(u))?.checked()?.body);
        }
        Ok(self.call(HttpRequest::get(format!("{}/me/drive/items/{}/content", self.base, url_encode(&f.id))))?.body)
    }

    fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile> {
        if let Ok(mut g) = self.list_cache.lock() {
            *g = None;
        }
        let item = if data.len() <= Self::SIMPLE_LIMIT {
            let mut req = HttpRequest::new("PUT", format!("{}{}:/content", self.base, Self::item_path(name))).header("Content-Type", "application/octet-stream").body(data.to_vec());
            if let Some(e) = existing {
                req = req.header("If-Match", e.rev.clone());
            }
            self.call(req)?.json()?
        } else {
            let mut req = HttpRequest::new("POST", format!("{}{}:/createUploadSession", self.base, Self::item_path(name))).json(&json!({"item": {"@microsoft.graph.conflictBehavior": "replace"}}));
            if let Some(e) = existing {
                req = req.header("If-Match", e.rev.clone());
            }
            let session = self.call(req)?.json()?;
            let url = session.get("uploadUrl").and_then(|u| u.as_str()).ok_or_else(|| CloudError::Data("no upload address".into()))?.to_string();
            let total = data.len();
            let mut last = Value::Null;
            let mut start = 0;
            while start < total {
                let end = (start + Self::CHUNK).min(total);
                // The upload address is pre-authorised: no Authorization header.
                let r = self.http.send(&HttpRequest::new("PUT", url.clone()).header("Content-Range", format!("bytes {start}-{}/{total}", end - 1)).body(data[start..end].to_vec()))?.checked()?;
                if end == total {
                    last = r.json()?;
                }
                start = end;
            }
            last
        };
        Self::file_from(&item).ok_or_else(|| CloudError::Data("unexpected OneDrive answer".into()))
    }

    fn trash(&self, f: &RemoteFile) -> Result<()> {
        if let Ok(mut g) = self.list_cache.lock() {
            *g = None;
        }
        self.call(HttpRequest::new("DELETE", format!("{}/me/drive/items/{}", self.base, url_encode(&f.id))))?;
        Ok(())
    }

    fn share_link(&self, f: &RemoteFile) -> Result<String> {
        let url = format!("{}/me/drive/items/{}/createLink", self.base, url_encode(&f.id));
        let tok = self.session.access_token()?;
        let mut resp = self.http.send(&HttpRequest::new("POST", url.clone()).bearer(&tok).json(&json!({"type": "view", "scope": "anonymous"})))?;
        if resp.status == 403 {
            // Work and school accounts often forbid anonymous links.
            resp = self.http.send(&HttpRequest::new("POST", url).bearer(&tok).json(&json!({"type": "view", "scope": "organization"})))?;
        }
        let v = resp.checked()?.json()?;
        v.pointer("/link/webUrl").and_then(|l| l.as_str()).map(str::to_string).ok_or_else(|| CloudError::Data("OneDrive gave no link".into()))
    }
}

// ---- WebDAV with email and password ------------------------------------------------------------

/// Nextcloud, ownCloud, SharePoint document libraries behind WebDAV, or any DMS that speaks it.
pub struct WebDav {
    http: Arc<dyn HttpClient>,
    /// Address of the user's files, e.g. `https://cloud.example.com/remote.php/dav/files/me`.
    base: String,
    auth: String,
}

impl WebDav {
    pub fn new(http: Arc<dyn HttpClient>, base: &str, email: &str, password: &str) -> Self {
        Self { http, base: base.trim_end_matches('/').to_string(), auth: format!("Basic {}", b64(format!("{email}:{password}").as_bytes())) }
    }

    fn call(&self, req: HttpRequest) -> Result<HttpResponse> {
        // Never transmit Basic credentials over plaintext HTTP to remote hosts (loopback allowed for local/test servers).
        if let Some(rest) = req.url.strip_prefix("http://") {
            let host = rest.split(['/', ':']).next().unwrap_or("");
            if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
                return Err(CloudError::Auth("Refused to send WebDAV credentials over unencrypted http://; use https://.".into()));
            }
        }
        self.http.send(&req.header("Authorization", self.auth.clone()))
    }

    fn url(&self, name: &str) -> String {
        format!("{}/{FOLDER}/{}", self.base, url_encode_path(name))
    }

    /// Check the address and the email / password. Returns Ok when the account can be used.
    #[cfg(test)]
    pub fn verify(&self) -> Result<()> {
        let r = self.call(HttpRequest::new("PROPFIND", format!("{}/", self.base)).header("Depth", "0"))?;
        match r.status {
            200..=299 => Ok(()),
            401 | 403 => Err(CloudError::Auth("the email or password was not accepted".into())),
            s => Err(CloudError::Http { status: s, body: r.text() }),
        }
    }

    fn ensure_folder(&self) -> Result<()> {
        let r = self.call(HttpRequest::new("MKCOL", format!("{}/{FOLDER}/", self.base)))?;
        match r.status {
            201 | 405 | 301 => Ok(()), // created, or already there
            _ => r.checked().map(|_| ()),
        }
    }

    fn parse_multistatus(&self, xml: &str) -> Vec<RemoteFile> {
        let Ok(doc) = roxmltree::Document::parse(xml) else { return Vec::new() };
        let mut out = Vec::new();
        for resp in doc.descendants().filter(|n| n.tag_name().name() == "response") {
            let text = |tag: &str| resp.descendants().find(|n| n.tag_name().name() == tag).and_then(|n| n.text()).map(str::trim).unwrap_or("").to_string();
            if resp.descendants().any(|n| n.tag_name().name() == "collection") {
                continue;
            }
            let href = super::url_decode(&text("href"));
            let name = href.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            out.push(RemoteFile {
                id: name.clone(),
                name,
                size: text("getcontentlength").parse().unwrap_or(0),
                modified: parse_time(&text("getlastmodified")),
                rev: text("getetag").trim_matches('"').to_string(),
            });
        }
        out
    }

    const PROPFIND: &'static str = r#"<?xml version="1.0"?><d:propfind xmlns:d="DAV:"><d:prop><d:getlastmodified/><d:getcontentlength/><d:getetag/><d:resourcetype/></d:prop></d:propfind>"#;
}

impl CloudProvider for WebDav {
    fn id(&self) -> &'static str {
        "webdav"
    }

    fn list(&self) -> Result<Vec<RemoteFile>> {
        let r = self.call(HttpRequest::new("PROPFIND", format!("{}/{FOLDER}/", self.base)).header("Depth", "1").header("Content-Type", "application/xml").body(Self::PROPFIND.as_bytes().to_vec()))?;
        if r.status == 404 {
            return Ok(Vec::new());
        }
        Ok(self.parse_multistatus(&r.checked()?.text()).into_iter().filter(|f| is_notes(&f.name)).collect())
    }

    fn download(&self, f: &RemoteFile) -> Result<Vec<u8>> {
        Ok(self.call(HttpRequest::get(self.url(&f.name)))?.checked()?.body)
    }

    fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile> {
        self.ensure_folder()?;
        let mut req = HttpRequest::new("PUT", self.url(name)).header("Content-Type", "application/octet-stream").body(data.to_vec());
        match existing {
            Some(e) => req = req.header("If-Match", format!("\"{}\"", e.rev)),
            None => req = req.header("If-None-Match", "*"),
        }
        self.call(req)?.checked()?;
        let r = self.call(HttpRequest::new("PROPFIND", self.url(name)).header("Depth", "0").header("Content-Type", "application/xml").body(Self::PROPFIND.as_bytes().to_vec()))?.checked()?;
        self.parse_multistatus(&r.text()).into_iter().next().ok_or_else(|| CloudError::Data("the server did not describe the uploaded file".into()))
    }

    fn trash(&self, f: &RemoteFile) -> Result<()> {
        self.call(HttpRequest::new("DELETE", self.url(&f.name)))?.checked().map(|_| ())
    }

    fn share_link(&self, f: &RemoteFile) -> Result<String> {
        // Nextcloud / ownCloud share API; other servers have no standard way.
        let root = self.base.split("/remote.php").next().filter(|r| *r != self.base).ok_or_else(|| CloudError::Unsupported("this server does not offer share links over WebDAV".into()))?;
        let path = format!("/{FOLDER}/{}", f.name);
        let r = self.call(HttpRequest::new("POST", format!("{root}/ocs/v2.php/apps/files_sharing/api/v1/shares?format=json")).header("OCS-APIRequest", "true").form(&[("path", &path), ("shareType", "3")]))?.checked()?.json()?;
        r.pointer("/ocs/data/url").and_then(|u| u.as_str()).map(str::to_string).ok_or_else(|| CloudError::Data("the server gave no link".into()))
    }
}

// ---- A plain folder (iCloud Drive, or any folder another program syncs) ------------------------------

/// iCloud has no web interface for other programs; what it does offer is a folder on the computer
/// (iCloud Drive) that Apple's own software keeps in sync. This provider writes there.
pub struct LocalFolder {
    dir: PathBuf,
    label: String,
}

impl LocalFolder {
    pub fn new(dir: &Path, label: &str) -> Self {
        Self { dir: dir.join(FOLDER), label: label.to_string() }
    }

    fn describe(path: &Path) -> Option<RemoteFile> {
        let md = fs::metadata(path).ok()?;
        if !md.is_file() {
            return None;
        }
        let mtime = md.modified().ok()?;
        let dt: DateTime<Utc> = mtime.into();
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(RemoteFile { id: name.clone(), name, size: md.len(), modified: dt, rev: format!("{}-{}", md.len(), dt.timestamp_nanos_opt().unwrap_or(0)) })
    }
}

/// The iCloud Drive folder, if iCloud for Windows (or a Mac) has made one.
pub fn icloud_drive_dir() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    [home.join("iCloudDrive"), home.join("Library/Mobile Documents/com~apple~CloudDocs")].into_iter().find(|p| p.is_dir())
}

impl CloudProvider for LocalFolder {
    fn id(&self) -> &'static str {
        "folder"
    }

    fn list(&self) -> Result<Vec<RemoteFile>> {
        let Ok(rd) = fs::read_dir(&self.dir) else { return Ok(Vec::new()) };
        Ok(rd.filter_map(|e| e.ok()).filter_map(|e| Self::describe(&e.path())).filter(|f| is_notes(&f.name)).collect())
    }

    fn download(&self, f: &RemoteFile) -> Result<Vec<u8>> {
        if f.name.is_empty() || f.name.contains(['/', '\\']) || f.name.starts_with('.') || f.name.contains("..") {
            return Err(CloudError::Data("bad file name".into()));
        }
        fs::read(self.dir.join(&f.name)).map_err(|e| CloudError::Data(format!("cannot read {}: {e}", f.name)))
    }

    fn upload(&self, name: &str, data: &[u8], existing: Option<&RemoteFile>) -> Result<RemoteFile> {
        if name.contains(['/', '\\']) || name.starts_with('.') {
            return Err(CloudError::Data("bad file name".into()));
        }
        fs::create_dir_all(&self.dir).map_err(|e| CloudError::Data(e.to_string()))?;
        let path = self.dir.join(name);
        let now = Self::describe(&path);
        match (existing, &now) {
            (Some(e), Some(n)) if e.rev != n.rev => return Err(CloudError::Conflict),
            (Some(_), None) => return Err(CloudError::Conflict),
            (None, Some(_)) => return Err(CloudError::Conflict),
            _ => {}
        }
        let tmp = self.dir.join(format!(".{name}.part"));
        fs::write(&tmp, data).and_then(|_| fs::rename(&tmp, &path)).map_err(|e| CloudError::Data(format!("cannot write {name}: {e}")))?;
        Self::describe(&path).ok_or_else(|| CloudError::Data("the file vanished".into()))
    }

    fn trash(&self, f: &RemoteFile) -> Result<()> {
        if f.name.is_empty() || f.name.contains(['/', '\\']) || f.name.starts_with('.') || f.name.contains("..") {
            return Err(CloudError::Data("bad file name".into()));
        }
        let t = self.dir.join(".trash");
        fs::create_dir_all(&t).map_err(|e| CloudError::Data(e.to_string()))?;
        fs::rename(self.dir.join(&f.name), t.join(format!("{}-{}", Utc::now().timestamp(), f.name))).map_err(|e| CloudError::Data(e.to_string()))
    }

    fn share_link(&self, _f: &RemoteFile) -> Result<String> {
        Err(CloudError::Unsupported(format!("{} has no link API for other programs; right-click the file in File Explorer and choose Share", self.label)))
    }
}

// ---- configuration -------------------------------------------------------------------------

/// What the user typed into Settings > Cloud. Secrets (tokens, the WebDAV password) are not here;
/// they live in the vault.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CloudConfig {
    #[serde(default)]
    pub google: super::oauth::OAuthApp,
    #[serde(default)]
    pub microsoft: super::oauth::OAuthApp,
    #[serde(default)]
    pub webdav_url: String,
    #[serde(default)]
    pub webdav_email: String,
    #[serde(default)]
    pub icloud_dir: Option<PathBuf>,
    /// Desktop-app services (`Kind::id`) the user has switched on: their sync folder gets a NoteSys folder.
    #[serde(default)]
    pub folder_services: Vec<String>,
    /// Services from Setup that were already switched on once (so turning one off sticks).
    #[serde(default)]
    pub adopted: Vec<String>,
    /// iCloud through CloudKit JS (see `cloudkit.rs`).
    #[serde(default)]
    pub cloudkit: super::cloudkit::CloudKitConfig,
}

/// The app registrations shipped inside the program, so users only click Connect and sign in.
/// Whatever the user typed under Advanced wins over these.
pub fn bundled() -> CloudConfig {
    bundled_from(include_str!("../../assets/cloud/clients.json"), &BUILD_TIME)
}

/// Registrations given when the program is built (`NOTESYS_GOOGLE_CLIENT_ID=... cargo build`), so a
/// build server can keep them as secrets instead of committing them. They win over `clients.json`.
const BUILD_TIME: [(&str, Option<&str>); 6] = [
    ("/google/client_id", option_env!("NOTESYS_GOOGLE_CLIENT_ID")),
    ("/google/client_secret", option_env!("NOTESYS_GOOGLE_CLIENT_SECRET")),
    ("/microsoft/client_id", option_env!("NOTESYS_MS_CLIENT_ID")),
    ("/cloudkit/container", option_env!("NOTESYS_CLOUDKIT_CONTAINER")),
    ("/cloudkit/api_token", option_env!("NOTESYS_CLOUDKIT_API_TOKEN")),
    ("/cloudkit/environment", option_env!("NOTESYS_CLOUDKIT_ENVIRONMENT")),
];

/// The registrations in `json`, with non-empty build-time values laid over them.
pub fn bundled_from(json: &str, overrides: &[(&str, Option<&str>)]) -> CloudConfig {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let s = |p: &str| -> String {
        match overrides.iter().find(|(k, _)| *k == p).and_then(|(_, o)| o.map(str::trim)).filter(|o| !o.is_empty()) {
            Some(o) => o.to_string(),
            None => v.pointer(p).and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
        }
    };
    let secret = s("/google/client_secret");
    CloudConfig {
        google: super::oauth::OAuthApp { client_id: s("/google/client_id"), client_secret: (!secret.is_empty()).then_some(secret) },
        microsoft: super::oauth::OAuthApp { client_id: s("/microsoft/client_id"), client_secret: None },
        cloudkit: super::cloudkit::CloudKitConfig { container: s("/cloudkit/container"), api_token: s("/cloudkit/api_token"), environment: if s("/cloudkit/environment").is_empty() { "production".into() } else { s("/cloudkit/environment") }, port: super::cloudkit::DEFAULT_PORT },
        ..Default::default()
    }
}

/// What is wrong with a set of registrations, in plain words (empty = fine). Empty values are fine:
/// that service just stays unavailable until its registration is added.
#[cfg(test)]
pub fn registration_problems(c: &CloudConfig) -> Vec<String> {
    let mut out = Vec::new();
    let id = c.google.client_id.trim();
    if !id.is_empty() && !(id.ends_with(".apps.googleusercontent.com") && id.len() > 40 && !id.contains(char::is_whitespace)) {
        out.push("Google client ID should look like 1234567890-abc...xyz.apps.googleusercontent.com (Credentials > OAuth client ID > Desktop app).".into());
    }
    if let Some(sec) = &c.google.client_secret
        && !id.is_empty()
        && (sec.trim().len() < 10 || sec.contains(char::is_whitespace))
    {
        out.push("Google client secret looks too short (it starts with GOCSPX- for new clients).".into());
    }
    let ms = c.microsoft.client_id.trim();
    let guid = ms.len() == 36 && ms.char_indices().all(|(i, ch)| if matches!(i, 8 | 13 | 18 | 23) { ch == '-' } else { ch.is_ascii_hexdigit() });
    if !ms.is_empty() && !guid {
        out.push("Microsoft application (client) ID should be a GUID like 00000000-0000-0000-0000-000000000000 (Entra > App registrations > Overview).".into());
    }
    let ck = &c.cloudkit;
    if ck.is_set() {
        if !ck.container.starts_with("iCloud.") || ck.container.contains(char::is_whitespace) {
            out.push("CloudKit container should look like iCloud.com.yourname.notesys.".into());
        }
        if ck.api_token.trim().len() < 32 {
            out.push("CloudKit API token looks too short (64 hex characters).".into());
        }
        if !matches!(ck.environment.as_str(), "production" | "development") {
            out.push("CloudKit environment must be production or development.".into());
        }
    }
    out
}

impl CloudConfig {
    /// This configuration with every empty key filled in from `base` (the bundled registrations).
    pub fn with_defaults(&self, base: &CloudConfig) -> CloudConfig {
        let mut c = self.clone();
        if c.google.client_id.trim().is_empty() {
            c.google = base.google.clone();
        }
        if c.microsoft.client_id.trim().is_empty() {
            c.microsoft = base.microsoft.clone();
        }
        if !c.cloudkit.is_set() {
            c.cloudkit = base.cloudkit.clone();
        }
        c
    }

    pub fn load(dir: &Path) -> CloudConfig {
        fs::read(dir.join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        let mut scrubbed = self.clone();
        scrubbed.google.client_secret = None;
        scrubbed.cloudkit.api_token.clear();
        let b = serde_json::to_vec_pretty(&scrubbed).map_err(|e| CloudError::Data(e.to_string()))?;
        fs::create_dir_all(dir).and_then(|_| fs::write(dir.join("config.json"), b)).map_err(|e| CloudError::Data(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::http::{PlainClient, testserver::{Seen, Server}};
    use super::super::oauth::{OAuthApp, Token, google_spec, microsoft_spec, now_secs};
    use super::super::vault::Vault;
    use super::*;

    fn session(spec: super::super::oauth::ProviderSpec, dir: &Path) -> Arc<Session> {
        let vault = Arc::new(Mutex::new(Vault::open(dir).unwrap()));
        let s = Session::new(spec, OAuthApp { client_id: "c".into(), client_secret: None }, Arc::new(PlainClient), vault);
        s.store(Token { access_token: "TOK".into(), refresh_token: None, expires_at: now_secs() + 3600 }).unwrap();
        Arc::new(s)
    }

    fn json_resp(v: Value) -> (u16, Vec<(String, String)>, Vec<u8>) {
        (200, vec![("Content-Type".into(), "application/json".into())], serde_json::to_vec(&v).unwrap())
    }

    // ---- Google Drive

    #[test]
    fn drive_lists_downloads_uploads_and_shares() {
        let srv = Server::start(|r: &Seen| {
            let p = r.path.as_str();
            if p.starts_with("/drive/v3/files?q=name%3D") {
                json_resp(json!({"files": [{"id": "F1"}]}))
            } else if p.starts_with("/drive/v3/files?q=%27F1%27") {
                json_resp(json!({"files": [
                    {"id": "a", "name": "Maths.notes", "size": "1234", "modifiedTime": "2026-11-01T10:00:00Z", "md5Checksum": "m1"},
                    {"id": "b", "name": "readme.txt", "size": "5", "modifiedTime": "2026-11-01T10:00:00Z", "md5Checksum": "m2"}]}))
            } else if p.starts_with("/drive/v3/files/a?alt=media") {
                (200, vec![], b"NOTES-BYTES".to_vec())
            } else if p.starts_with("/upload/drive/v3/files?uploadType=multipart") {
                json_resp(json!({"id": "new", "name": "Fresh.notes", "size": "3", "modifiedTime": "2026-11-02T10:00:00Z", "md5Checksum": "m9"}))
            } else if p.starts_with("/drive/v3/files/a/permissions") {
                json_resp(json!({"id": "perm"}))
            } else if p.starts_with("/drive/v3/files/a?fields=webViewLink") {
                json_resp(json!({"webViewLink": "https://drive.google.com/file/d/a/view"}))
            } else if p.starts_with("/drive/v3/files/a?fields=id") {
                json_resp(json!({"id": "a", "name": "Maths.notes", "size": "1234", "modifiedTime": "2026-11-01T10:00:00Z", "md5Checksum": "CHANGED"}))
            } else {
                (404, vec![], vec![])
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let d = GoogleDrive::with_base(session(google_spec(), dir.path()), Arc::new(PlainClient), &srv.base);
        let files = d.list().unwrap();
        assert_eq!(files.len(), 1, "only .notes files are listed: {files:?}");
        assert_eq!((files[0].name.as_str(), files[0].size, files[0].rev.as_str()), ("Maths.notes", 1234, "m1"));
        assert_eq!(d.download(&files[0]).unwrap(), b"NOTES-BYTES");
        let up = d.upload("Fresh.notes", b"abc", None).unwrap();
        assert_eq!(up.id, "new");
        let seen = srv.requests();
        let post = seen.iter().find(|r| r.path.contains("uploadType=multipart")).unwrap();
        assert!(post.header("content-type").unwrap().starts_with("multipart/related; boundary="));
        let body = String::from_utf8_lossy(&post.body).into_owned();
        assert!(body.contains("\"name\":\"Fresh.notes\"") && body.contains("\"parents\":[\"F1\"]") && body.contains("abc"), "{body}");
        assert_eq!(post.header("authorization"), Some("Bearer TOK"));
        assert_eq!(d.share_link(&files[0]).unwrap(), "https://drive.google.com/file/d/a/view");
        // The cloud copy changed since we looked: the update is refused instead of overwriting it.
        assert_eq!(d.upload("Maths.notes", b"mine", Some(&files[0])).unwrap_err(), CloudError::Conflict);
    }

    #[test]
    fn drive_creates_the_folder_on_first_upload() {
        let srv = Server::start(|r: &Seen| {
            if r.method == "GET" {
                json_resp(json!({"files": []}))
            } else if r.path.starts_with("/drive/v3/files?fields=id") {
                json_resp(json!({"id": "FOLD"}))
            } else {
                json_resp(json!({"id": "n", "name": "A.notes", "size": "1", "modifiedTime": "2026-11-02T10:00:00Z", "md5Checksum": "m"}))
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let d = GoogleDrive::with_base(session(google_spec(), dir.path()), Arc::new(PlainClient), &srv.base);
        assert!(d.list().unwrap().is_empty());
        d.upload("A.notes", b"x", None).unwrap();
        assert!(srv.requests().iter().any(|r| r.method == "POST" && String::from_utf8_lossy(&r.body).contains("google-apps.folder")));
    }

    // ---- OneDrive

    #[test]
    fn onedrive_lists_uploads_with_if_match_and_makes_links() {
        let srv = Server::start(|r: &Seen| {
            let p = r.path.as_str();
            if p.starts_with("/me/drive/root:/NoteSys:/children") {
                json_resp(json!({"value": [
                    {"id": "i1", "name": "Plan.notes", "size": 99, "lastModifiedDateTime": "2026-11-03T08:00:00Z", "eTag": "\"{E1},2\""},
                    {"id": "d1", "name": "sub", "size": 0, "folder": {}, "eTag": "x"}]}))
            } else if r.method == "PUT" && p.starts_with("/me/drive/root:/NoteSys/My%20Plan.notes:/content") {
                if r.header("if-match") == Some("\"{E1},2\"") {
                    json_resp(json!({"id": "i1", "name": "My Plan.notes", "size": 4, "lastModifiedDateTime": "2026-11-03T09:00:00Z", "eTag": "\"{E2},3\""}))
                } else {
                    (412, vec![], vec![])
                }
            } else if p.starts_with("/me/drive/items/i1/createLink") {
                if String::from_utf8_lossy(&r.body).contains("anonymous") { (403, vec![], vec![]) } else { json_resp(json!({"link": {"webUrl": "https://1drv.ms/u/s!abc"}})) }
            } else if p == "/me/drive/items/i1" && r.method == "GET" {
                json_resp(json!({"id": "i1"}))
            } else if p.starts_with("/me/drive/items/i1/content") {
                (200, vec![], b"DL".to_vec())
            } else {
                (404, vec![], vec![])
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let d = OneDrive::with_base(session(microsoft_spec(), dir.path()), Arc::new(PlainClient), &srv.base);
        let files = d.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].rev, "\"{E1},2\"");
        assert_eq!(d.download(&files[0]).unwrap(), b"DL");
        let up = d.upload("My Plan.notes", b"data", Some(&files[0])).unwrap();
        assert_eq!(up.rev, "\"{E2},3\"");
        // Someone else changed it: Graph answers 412 and that becomes a Conflict.
        let stale = RemoteFile { rev: "old".into(), ..files[0].clone() };
        assert_eq!(d.upload("My Plan.notes", b"data", Some(&stale)).unwrap_err(), CloudError::Conflict);
        assert_eq!(d.share_link(&files[0]).unwrap(), "https://1drv.ms/u/s!abc", "falls back to an organisation link when anonymous is refused");
    }

    #[test]
    fn onedrive_with_nothing_uploaded_yet_is_empty_and_big_files_use_sessions() {
        let srv = Server::start(|r: &Seen| {
            let p = r.path.as_str();
            if p.contains("/children") {
                (404, vec![], vec![])
            } else if p.contains("createUploadSession") {
                let me = r.header("host").unwrap_or("").to_string();
                json_resp(json!({"uploadUrl": format!("http://{me}/upload/xyz")}))
            } else if p == "/upload/xyz" {
                let range = r.header("content-range").unwrap_or("").to_string();
                if range.ends_with(&format!("-{}/{}", 4_300_000 - 1, 4_300_000)) {
                    json_resp(json!({"id": "big", "name": "Big.notes", "size": 4_300_000u64, "lastModifiedDateTime": "2026-11-03T09:00:00Z", "eTag": "\"b\""}))
                } else {
                    (202, vec![], b"{}".to_vec())
                }
            } else {
                (500, vec![], vec![])
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let d = OneDrive::with_base(session(microsoft_spec(), dir.path()), Arc::new(PlainClient), &srv.base);
        assert!(d.list().unwrap().is_empty());
        let big = vec![7u8; 4_300_000];
        let f = d.upload("Big.notes", &big, None).unwrap();
        assert_eq!(f.id, "big");
        let chunks: Vec<_> = srv.requests().into_iter().filter(|r| r.path == "/upload/xyz").collect();
        assert_eq!(chunks.len(), 2, "4.3 MB goes in two chunks of at most 3.2768 MB");
        assert!(chunks.iter().all(|c| c.header("authorization").is_none()), "the pre-authorised address must not get the token");
        assert_eq!(chunks[0].header("content-range"), Some("bytes 0-3276799/4300000"));
    }

    // ---- WebDAV

    fn dav_multistatus(entries: &[(&str, bool, u64, &str)]) -> String {
        let mut s = String::from(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">"#);
        for (href, coll, size, etag) in entries {
            s.push_str(&format!("<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:getlastmodified>Tue, 03 Nov 2026 08:00:00 GMT</d:getlastmodified><d:getcontentlength>{size}</d:getcontentlength><d:getetag>\"{etag}\"</d:getetag><d:resourcetype>{}</d:resourcetype></d:prop></d:propstat></d:response>", if *coll { "<d:collection/>" } else { "" }));
        }
        s + "</d:multistatus>"
    }

    #[test]
    fn drive_and_onedrive_cache_list_with_etag_304() {
        let srv = Server::start(|r: &Seen| {
            let p = r.path.as_str();
            if p.starts_with("/drive/v3/files?q=name%3D") {
                json_resp(json!({"files": [{"id": "F1"}]}))
            } else if p.starts_with("/drive/v3/files?q=%27F1%27") {
                if r.header("if-none-match") == Some("\"gd-v1\"") {
                    (304, vec![], vec![])
                } else {
                    (200, vec![("Content-Type".into(), "application/json".into()), ("ETag".into(), "\"gd-v1\"".into())], serde_json::to_vec(&json!({"files": [{"id": "a", "name": "Cached.notes", "size": "42", "modifiedTime": "2026-11-01T10:00:00Z", "md5Checksum": "m1"}]})).unwrap())
                }
            } else if p.starts_with("/me/drive/root:") {
                if r.header("if-none-match") == Some("\"od-v1\"") {
                    (304, vec![], vec![])
                } else {
                    (200, vec![("Content-Type".into(), "application/json".into()), ("ETag".into(), "\"od-v1\"".into())], serde_json::to_vec(&json!({"value": [{"id": "1", "name": "One.notes", "size": 99, "lastModifiedDateTime": "2026-11-01T10:00:00Z", "eTag": "e1"}]})).unwrap())
                }
            } else {
                (404, vec![], vec![])
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let gd = GoogleDrive::with_base(session(google_spec(), dir.path()), Arc::new(PlainClient), &srv.base);
        let first = gd.list().unwrap();
        let second = gd.list().unwrap();
        assert_eq!(first, second);
        assert_eq!(first[0].name, "Cached.notes");

        let od = OneDrive::with_base(session(microsoft_spec(), dir.path()), Arc::new(PlainClient), &srv.base);
        let od1 = od.list().unwrap();
        let od2 = od.list().unwrap();
        assert_eq!(od1, od2);
        assert_eq!(od1[0].name, "One.notes");
        assert!(srv.requests().iter().any(|r| r.header("if-none-match") == Some("\"gd-v1\"")));
        assert!(srv.requests().iter().any(|r| r.header("if-none-match") == Some("\"od-v1\"")));
    }

    #[test]
    fn webdav_logs_in_with_email_and_password_and_lists_files() {
        let srv = Server::start(|r: &Seen| {
            let ok = r.header("authorization") == Some("Basic bWVAZXhhbXBsZS5jb206cGE1NQ==");
            if !ok {
                return (401, vec![], vec![]);
            }
            match (r.method.as_str(), r.path.as_str()) {
                ("PROPFIND", "/dav/") => (207, vec![], dav_multistatus(&[("/dav/", true, 0, "r")]).into_bytes()),
                ("PROPFIND", "/dav/NoteSys/") => (207, vec![], dav_multistatus(&[("/dav/NoteSys/", true, 0, "c"), ("/dav/NoteSys/My%20Notes.notes", false, 321, "e1"), ("/dav/NoteSys/x.txt", false, 1, "e2")]).into_bytes()),
                ("GET", "/dav/NoteSys/My%20Notes.notes") => (200, vec![], b"BYTES".to_vec()),
                _ => (404, vec![], vec![]),
            }
        });
        let ok = WebDav::new(Arc::new(PlainClient), &format!("{}/dav", srv.base), "me@example.com", "pa55");
        ok.verify().unwrap();
        let files = ok.list().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!((files[0].name.as_str(), files[0].size, files[0].rev.as_str()), ("My Notes.notes", 321, "e1"));
        assert_eq!(files[0].modified.to_rfc3339(), "2026-11-03T08:00:00+00:00");
        assert_eq!(ok.download(&files[0]).unwrap(), b"BYTES");
        let bad = WebDav::new(Arc::new(PlainClient), &format!("{}/dav", srv.base), "me@example.com", "wrong");
        assert!(matches!(bad.verify(), Err(CloudError::Auth(_))));
    }

    #[test]
    fn webdav_uploads_are_conditional() {
        let etag = Arc::new(Mutex::new("v1".to_string()));
        let e2 = etag.clone();
        let srv = Server::start(move |r: &Seen| match (r.method.as_str(), r.path.as_str()) {
            ("MKCOL", _) => (405, vec![], vec![]),
            ("PUT", "/dav/NoteSys/A.notes") => {
                let cur = e2.lock().unwrap().clone();
                match (r.header("if-match"), r.header("if-none-match")) {
                    (Some(m), _) if m != format!("\"{cur}\"") => (412, vec![], vec![]),
                    (None, Some("*")) if cur != "none" => (412, vec![], vec![]),
                    _ => {
                        *e2.lock().unwrap() = "v2".into();
                        (204, vec![], vec![])
                    }
                }
            }
            ("PROPFIND", "/dav/NoteSys/A.notes") => (207, vec![], dav_multistatus(&[("/dav/NoteSys/A.notes", false, 3, &e2.lock().unwrap())]).into_bytes()),
            ("DELETE", _) => (204, vec![], vec![]),
            _ => (404, vec![], vec![]),
        });
        let d = WebDav::new(Arc::new(PlainClient), &format!("{}/dav", srv.base), "a", "b");
        let existing = RemoteFile { id: "A.notes".into(), name: "A.notes".into(), size: 1, modified: Utc::now(), rev: "v1".into() };
        let up = d.upload("A.notes", b"new", Some(&existing)).unwrap();
        assert_eq!(up.rev, "v2");
        assert_eq!(d.upload("A.notes", b"again", Some(&existing)).unwrap_err(), CloudError::Conflict, "the stale etag must be refused");
        assert_eq!(d.upload("A.notes", b"fresh", None).unwrap_err(), CloudError::Conflict, "a new upload must not overwrite a file that exists");
        d.trash(&up).unwrap();
    }

    #[test]
    fn webdav_share_links_use_the_nextcloud_api_only_when_available() {
        let srv = Server::start(|r: &Seen| {
            if r.path.starts_with("/ocs/v2.php/apps/files_sharing/api/v1/shares") && r.header("ocs-apirequest") == Some("true") && String::from_utf8_lossy(&r.body).contains("shareType=3") {
                json_resp(json!({"ocs": {"data": {"url": "https://cloud.example/s/AbC123"}}}))
            } else {
                (404, vec![], vec![])
            }
        });
        let f = RemoteFile { id: "A".into(), name: "A.notes".into(), size: 1, modified: Utc::now(), rev: "e".into() };
        let nc = WebDav::new(Arc::new(PlainClient), &format!("{}/remote.php/dav/files/me", srv.base), "a", "b");
        assert_eq!(nc.share_link(&f).unwrap(), "https://cloud.example/s/AbC123");
        let other = WebDav::new(Arc::new(PlainClient), "http://dms.example/webdav", "a", "b");
        assert!(matches!(other.share_link(&f), Err(CloudError::Unsupported(_))));
    }

    // ---- plain folder

    #[test]
    fn a_plain_folder_provider_detects_conflicts_and_keeps_a_trash() {
        let dir = tempfile::tempdir().unwrap();
        let p = LocalFolder::new(dir.path(), "iCloud Drive");
        assert!(p.list().unwrap().is_empty());
        let a = p.upload("A.notes", b"one", None).unwrap();
        assert_eq!(p.list().unwrap().len(), 1);
        assert_eq!(p.download(&a).unwrap(), b"one");
        assert_eq!(p.upload("A.notes", b"clash", None).unwrap_err(), CloudError::Conflict);
        std::thread::sleep(std::time::Duration::from_millis(15));
        let b = p.upload("A.notes", b"two!", Some(&a)).unwrap();
        assert_ne!(a.rev, b.rev);
        assert_eq!(p.upload("A.notes", b"three", Some(&a)).unwrap_err(), CloudError::Conflict, "the first version is stale now");
        assert!(p.upload("../evil.notes", b"x", None).is_err());
        p.trash(&b).unwrap();
        assert!(p.list().unwrap().is_empty());
        assert!(dir.path().join("NoteSys/.trash").read_dir().unwrap().count() == 1);
        assert!(matches!(p.share_link(&b), Err(CloudError::Unsupported(_))));
    }

    #[test]
    fn the_config_round_trips_without_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let c = CloudConfig { google: OAuthApp { client_id: "g".into(), client_secret: None }, webdav_url: "https://x/dav".into(), webdav_email: "me@x".into(), ..Default::default() };
        c.save(dir.path()).unwrap();
        assert_eq!(CloudConfig::load(dir.path()), c);
        assert!(!fs::read_to_string(dir.path().join("config.json")).unwrap().contains("password"));
    }
}

#[cfg(test)]
mod bundled_tests {
    use super::*;

    #[test]
    fn the_shipped_registrations_parse_and_the_users_own_keys_win() {
        let b = bundled();
        assert_eq!(b.cloudkit.environment, "production");
        // simulate a publisher's build
        let mut shipped = b.clone();
        shipped.google.client_id = "shipped-google".into();
        shipped.microsoft.client_id = "shipped-ms".into();
        shipped.cloudkit.container = "iCloud.shipped".into();
        shipped.cloudkit.api_token = "tok".into();
        let empty = CloudConfig::default();
        let e = empty.with_defaults(&shipped);
        assert_eq!((e.google.client_id.as_str(), e.microsoft.client_id.as_str(), e.cloudkit.container.as_str()), ("shipped-google", "shipped-ms", "iCloud.shipped"));
        let mut mine = CloudConfig::default();
        mine.google.client_id = "mine".into();
        assert_eq!(mine.with_defaults(&shipped).google.client_id, "mine");
        assert_eq!(mine.with_defaults(&shipped).microsoft.client_id, "shipped-ms");
    }

    #[test]
    fn registrations_come_from_clients_json_and_build_time_values_win() {
        let json = r#"{"google":{"client_id":" a.apps.googleusercontent.com ","client_secret":""},"microsoft":{"client_id":"11111111-2222-3333-4444-555555555555"},"cloudkit":{"container":"","api_token":"","environment":""}}"#;
        let c = bundled_from(json, &[]);
        assert_eq!(c.google.client_id, "a.apps.googleusercontent.com");
        assert_eq!(c.google.client_secret, None, "an empty secret is no secret");
        assert_eq!(c.cloudkit.environment, "production");
        let c = bundled_from(json, &[("/microsoft/client_id", Some("99999999-2222-3333-4444-555555555555")), ("/google/client_secret", Some("  ")), ("/cloudkit/container", None)]);
        assert_eq!(c.microsoft.client_id, "99999999-2222-3333-4444-555555555555");
        assert_eq!(c.google.client_secret, None, "a blank override changes nothing");
        assert!(bundled_from("not json", &[]).google.client_id.is_empty());
    }

    #[test]
    fn typos_in_registrations_are_named_and_empty_ones_are_fine() {
        assert!(registration_problems(&CloudConfig::default()).is_empty());
        let mut c = CloudConfig::default();
        c.google.client_id = "1234567890-abcdefghijklmnopqrstuvwxyz012345.apps.googleusercontent.com".into();
        c.google.client_secret = Some("GOCSPX-abcdefghijklmnop".into());
        c.microsoft.client_id = "11111111-2222-3333-4444-555555555555".into();
        c.cloudkit.container = "iCloud.com.example.notesys".into();
        c.cloudkit.api_token = "a".repeat(64);
        c.cloudkit.environment = "production".into();
        assert_eq!(registration_problems(&c), Vec::<String>::new());
        c.google.client_id = "my-client".into();
        c.microsoft.client_id = "not-a-guid".into();
        c.cloudkit.container = "com.example".into();
        c.cloudkit.api_token = "short".into();
        c.cloudkit.environment = "prod".into();
        assert_eq!(registration_problems(&c).len(), 5);
    }

    #[test]
    fn the_registrations_shipped_in_this_build_are_well_formed() {
        let problems = registration_problems(&bundled());
        assert!(problems.is_empty(), "fix assets/cloud/clients.json: {problems:?}");
    }
}
