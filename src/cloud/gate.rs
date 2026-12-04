//! The Phase 2E verification gate: one end-to-end run through everything the cloud code promises,
//! against an in-memory Google Drive stand-in on the loopback interface.
//!
//! What it proves: PKCE sign-in through the browser redirect; the sign-in lands in the encrypted
//! vault and nowhere in plain text; an upload; an edit made "on another computer" merged with an edit
//! made here without loss; a share link; the cloud copy going to the service's trash when the
//! notebook is deleted. What it cannot prove: that Google's real servers accept these requests, that
//! WinHTTP's TLS works (Windows only), or that a person can complete the consent screen.

#![cfg(test)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::http::testserver::{Seen, Server};
use super::manager::{CloudManager, Event, Item, Kind};
use crate::model::archive::{NotebookAssets, load_notes_archive, save_notes_archive};
use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};

#[derive(Default)]
struct Drive {
    /// id -> (name, bytes, trashed)
    files: HashMap<String, (String, Vec<u8>, bool)>,
    next: u32,
    shared: Vec<String>,
    tokens_seen: Vec<String>,
}

fn md5ish(b: &[u8]) -> String {
    Sha256::digest(b).iter().take(8).map(|x| format!("{x:02x}")).collect()
}

fn file_json(id: &str, name: &str, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({"id": id, "name": name, "size": bytes.len().to_string(), "modifiedTime": "2026-11-24T10:00:00Z", "md5Checksum": md5ish(bytes)})
}

fn handler(state: Arc<Mutex<Drive>>) -> impl Fn(&Seen) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync + 'static {
    move |r| {
        let json = |v: serde_json::Value| (200, vec![("Content-Type".to_string(), "application/json".to_string())], serde_json::to_vec(&v).unwrap());
        let mut d = state.lock().unwrap();
        let body = String::from_utf8_lossy(&r.body).into_owned();
        if r.path == "/token" {
            return if body.contains("grant_type=authorization_code") && body.contains("code=GOODCODE") && body.contains("code_verifier=") {
                json(serde_json::json!({"access_token": "ACCESS-SECRET-1", "refresh_token": "REFRESH-SECRET-1", "expires_in": 3600}))
            } else {
                (400, vec![], b"{}".to_vec())
            };
        }
        // Everything else needs the token.
        let auth = r.header("authorization").unwrap_or("").to_string();
        d.tokens_seen.push(auth.clone());
        if auth != "Bearer ACCESS-SECRET-1" {
            return (401, vec![], vec![]);
        }
        let p = r.path.as_str();
        if p.starts_with("/drive/v3/files?q=name%3D") {
            return json(serde_json::json!({"files": [{"id": "FOLDER"}]}));
        }
        if p.starts_with("/drive/v3/files?q=%27FOLDER%27") {
            let list: Vec<_> = d.files.iter().filter(|(_, (_, _, t))| !*t).map(|(id, (n, b, _))| file_json(id, n, b)).collect();
            return json(serde_json::json!({"files": list}));
        }
        if p.starts_with("/upload/drive/v3/files?uploadType=multipart") {
            // Pull the bytes out of the multipart body: after the second blank line, before the closing boundary.
            let split = r.body.windows(4).enumerate().filter(|(_, w)| *w == b"\r\n\r\n").map(|(i, _)| i).collect::<Vec<_>>();
            let boundary = body.lines().next().unwrap_or("").to_string();
            let data = r.body[split[1] + 4..r.body.len() - (boundary.len() + 4)].to_vec();
            let name = body.split("\"name\":\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("x.notes").to_string();
            d.next += 1;
            let id = format!("F{}", d.next);
            let j = file_json(&id, &name, &data);
            d.files.insert(id, (name, data, false));
            return json(j);
        }
        if let Some(rest) = p.strip_prefix("/upload/drive/v3/files/") {
            let id = rest.split('?').next().unwrap_or("").to_string();
            if let Some(f) = d.files.get_mut(&id) {
                f.1 = r.body.clone();
                let j = file_json(&id, &f.0, &f.1);
                return json(j);
            }
        }
        if let Some(rest) = p.strip_prefix("/drive/v3/files/") {
            let id = rest.split(['?', '/']).next().unwrap_or("").to_string();
            if p.contains("/permissions") {
                d.shared.push(id);
                return json(serde_json::json!({"id": "perm"}));
            }
            if r.method == "PATCH" && body.contains("\"trashed\":true") {
                if let Some(f) = d.files.get_mut(&id) {
                    f.2 = true;
                }
                return json(serde_json::json!({}));
            }
            if p.contains("alt=media") {
                return match d.files.get(&id) {
                    Some(f) => (200, vec![], f.1.clone()),
                    None => (404, vec![], vec![]),
                };
            }
            if p.contains("webViewLink") {
                return json(serde_json::json!({"webViewLink": format!("https://drive.example/{id}")}));
            }
            if let Some(f) = d.files.get(&id) {
                return json(file_json(&id, &f.0, &f.1));
            }
        }
        (404, vec![], vec![])
    }
}

fn wait_until(m: &mut CloudManager, mut f: impl FnMut(&mut CloudManager, Vec<Event>) -> bool) {
    for _ in 0..600 {
        let ev = m.poll();
        if f(m, ev) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out: {:?}", m.log);
}

/// What the user's browser does after signing in: follow the redirect with the code.
fn browser_follows(auth_url: &str, code: &str) {
    let redirect = auth_url.split("redirect_uri=").nth(1).and_then(|s| s.split('&').next()).map(super::url_decode).unwrap();
    let state = auth_url.split("state=").nth(1).and_then(|s| s.split('&').next()).unwrap().to_string();
    let port: u16 = redirect.trim_start_matches("http://127.0.0.1:").trim_end_matches('/').parse().unwrap();
    assert!(auth_url.contains("code_challenge_method=S256") && auth_url.contains("code_challenge="));
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(format!("GET /?code={code}&state={state} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
    let mut sink = Vec::new();
    let _ = s.read_to_end(&mut sink);
}

#[test]
fn phase_2e_gate_google_drive_end_to_end() {
    let state = Arc::new(Mutex::new(Drive::default()));
    let srv = Server::start(handler(state.clone()));
    let tmp = tempfile::tempdir().unwrap();
    let cloud = tmp.path().join("cloud");
    let mut m = CloudManager::new(&cloud);
    m.endpoints.google_token = Some(format!("{}/token", srv.base));
    m.endpoints.drive_base = Some(srv.base.clone());
    m.config.google.client_id = "client-id-123".into();
    m.save_config();
    m.rebuild_sessions();

    // 1. Sign in (PKCE through the browser redirect).
    assert!(!m.is_connected(Kind::Google));
    m.connect(Kind::Google);
    let mut connected = false;
    wait_until(&mut m, |_, events| {
        for e in events {
            match e {
                Event::OpenBrowser(url) => browser_follows(&url, "GOODCODE"),
                Event::Connected(Kind::Google, r) => {
                    assert!(r.is_ok(), "{r:?}");
                    connected = true;
                }
                _ => {}
            }
        }
        connected
    });
    assert!(m.is_connected(Kind::Google));

    // 2. First sync uploads the notebook.
    let mut nb = Notebook::new("Gate notebook", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
    nb.pages.push(crate::model::document::Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
    let path = tmp.path().join("gate.notes");
    save_notes_archive(&path, &nb, &NotebookAssets::default()).unwrap();
    let item = Item { id: nb.id, title: nb.title.clone(), path: path.clone() };
    let sync = |m: &mut CloudManager| {
        m.sync(Kind::Google, vec![item.clone()]);
        let mut last = None;
        wait_until(m, |m, events| {
            for e in events {
                if let Event::Synced { result, .. } = e {
                    last = Some(result.map_err(|e| e.to_string()));
                }
            }
            !m.busy.contains("sync/google")
        });
        last.expect("a sync result").expect("sync ok")
    };
    assert_eq!(sync(&mut m).action, super::sync::Action::Uploaded);
    assert_eq!(state.lock().unwrap().files.len(), 1);

    // 3. Edits on both sides: one here (page 0), one "on another computer" (page 1) straight in the cloud.
    let (mut here, a) = load_notes_archive(&path).unwrap();
    here.pages[0].width_mm = 111.0;
    save_notes_archive(&path, &here, &a).unwrap();
    {
        let mut d = state.lock().unwrap();
        let (_, entry) = d.files.iter_mut().next().unwrap();
        let p2 = tmp.path().join("remote.notes");
        std::fs::write(&p2, &entry.1).unwrap();
        let (mut there, a) = load_notes_archive(&p2).unwrap();
        there.pages[1].width_mm = 222.0;
        save_notes_archive(&p2, &there, &a).unwrap();
        entry.1 = std::fs::read(&p2).unwrap();
    }
    let o = sync(&mut m);
    assert_eq!(o.action, super::sync::Action::Merged, "{o:?}");
    assert!(o.conflicts.is_empty());
    let (merged, _) = load_notes_archive(&path).unwrap();
    assert_eq!((merged.pages[0].width_mm, merged.pages[1].width_mm), (111.0, 222.0), "both edits survive");
    assert_eq!(state.lock().unwrap().files.values().next().unwrap().1, std::fs::read(&path).unwrap(), "the cloud holds the merged file");

    // 4. A share link.
    m.share_link(Kind::Google, &item);
    let mut link = None;
    wait_until(&mut m, |_, events| {
        for e in events {
            if let Event::Link { result, .. } = e {
                link = Some(result);
            }
        }
        link.is_some()
    });
    assert!(link.unwrap().unwrap().starts_with("https://drive.example/F"), "a link was made");
    assert_eq!(state.lock().unwrap().shared.len(), 1);

    // 5. Deleting the notebook for good sends the cloud copy to the service's trash.
    m.trash_remote(nb.id);
    wait_until(&mut m, |m, _| !m.is_synced(nb.id));
    assert!(state.lock().unwrap().files.values().all(|f| f.2), "the cloud copy is in the service's trash");

    // 6. Secrets: the tokens are only in the encrypted vault, never in plain text on disk, and every request carried the bearer token.
    for entry in walk(&cloud) {
        let bytes = std::fs::read(&entry).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("ACCESS-SECRET-1") && !text.contains("REFRESH-SECRET-1"), "{} holds a token in plain text", entry.display());
    }
    assert!(cloud.join("vault.bin").exists());
    assert!(state.lock().unwrap().tokens_seen.iter().all(|t| t == "Bearer ACCESS-SECRET-1"));

    // 7. Signing out forgets the token; a new manager on the same folder is signed out too.
    m.disconnect(Kind::Google);
    assert!(!m.is_connected(Kind::Google));
    let again = CloudManager::new(&cloud);
    assert!(!again.is_connected(Kind::Google));
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
    }
    out
}
