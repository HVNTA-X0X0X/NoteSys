//! Local-Network (LAN) Peer-to-Peer TCP Transport for `CollabDoc` CRDT (C020 / G044).
//!
//! Optional offline-first LAN sync: one peer hosts a room on TCP with a shared PIN/token,
//! other peers connect on the local Wi-Fi/LAN, and newline-delimited JSON `CollabOp` batches
//! converge deterministically through the existing `CollabDoc::merge_remote` CRDT.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use super::collab::CollabOp;

const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

#[derive(serde::Serialize, serde::Deserialize)]
struct WireBatch {
    pin: String,
    ops: Vec<CollabOp>,
}

pub struct LanCollabSession {
    pub local_addr: SocketAddr,
    pub room_pin: String,
    peers: Arc<Mutex<Vec<TcpStream>>>,
    incoming_rx: mpsc::Receiver<Vec<CollabOp>>,
    closed: Arc<std::sync::atomic::AtomicBool>,
}

impl LanCollabSession {
    /// Start hosting a LAN collaborative room on `0.0.0.0:<port>` (use `0` for OS-assigned port).
    pub fn host(port: u16, room_pin: impl Into<String>) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|e| format!("LAN bind failed: {e}"))?;
        let local_addr = listener.local_addr().map_err(|e| e.to_string())?;
        let pin = room_pin.into();
        let peers: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let p_acc = Arc::clone(&peers);
        let c_acc = Arc::clone(&closed);
        let pin_acc = pin.clone();
        let _ = std::thread::Builder::new().name("notesys-lan-host".into()).spawn(move || {
            for stream in listener.incoming() {
                if c_acc.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if let Ok(s) = stream {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
                    if let Ok(cloned) = s.try_clone() {
                        let mut list = p_acc.lock().unwrap_or_else(|e| e.into_inner());
                        if list.len() < 16 {
                            list.push(cloned);
                        }
                    }
                    spawn_reader(s, pin_acc.clone(), tx.clone(), Arc::clone(&c_acc));
                }
            }
        });

        Ok(Self { local_addr, room_pin: pin, peers, incoming_rx: rx, closed })
    }

    /// Connect as a LAN peer to a hosted room address (`host:port`) with matching PIN.
    pub fn join(addr: &str, room_pin: impl Into<String>) -> Result<Self, String> {
        let parsed: SocketAddr = addr.parse().map_err(|e| format!("Invalid address `{addr}`: {e}"))?;
        let stream = TcpStream::connect_timeout(&parsed, Duration::from_secs(5))
            .map_err(|e| format!("Could not connect to {addr}: {e}"))?;
        let local_addr = stream.local_addr().map_err(|e| e.to_string())?;
        let pin = room_pin.into();
        let peers: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        if let Ok(c) = stream.try_clone() {
            peers.lock().unwrap_or_else(|e| e.into_inner()).push(c);
        }
        let (tx, rx) = mpsc::channel();
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        spawn_reader(stream, pin.clone(), tx, Arc::clone(&closed));
        Ok(Self { local_addr, room_pin: pin, peers, incoming_rx: rx, closed })
    }

    /// Broadcast a batch of CRDT operations to all connected LAN peers.
    pub fn broadcast(&self, ops: Vec<CollabOp>) -> Result<(), String> {
        if ops.is_empty() {
            return Ok(());
        }
        let batch = WireBatch { pin: self.room_pin.clone(), ops };
        let mut line = serde_json::to_string(&batch).map_err(|e| e.to_string())?;
        line.push('\n');
        let bytes = line.as_bytes();
        let mut guard = self.peers.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain_mut(|s| s.write_all(bytes).is_ok());
        Ok(())
    }

    /// Non-blocking poll of incoming operation batches received from LAN peers.
    pub fn poll_incoming(&self) -> Vec<CollabOp> {
        let mut out = Vec::new();
        while let Ok(batch) = self.incoming_rx.try_recv() {
            out.extend(batch);
        }
        out
    }

    pub fn peer_count(&self) -> usize {
        self.peers.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Generate a zero-server copyable Share Session Ticket (`notesys://collab/<ip>:<port>#<pin>`).
    #[allow(dead_code)]
    pub fn share_ticket(&self) -> String {
        let ip = detect_local_lan_ip().unwrap_or_else(|| self.local_addr.ip().to_string());
        format!("notesys://collab/{}:{}#{}", ip, self.local_addr.port(), self.room_pin)
    }

    /// Join a serverless P2P session directly from a Share Session Ticket (`notesys://collab/<ip>:<port>#<pin>`).
    #[allow(dead_code)]
    pub fn join_ticket(ticket: &str) -> Result<Self, String> {
        let (addr, pin) = parse_session_ticket(ticket)?;
        Self::join(&addr, pin)
    }
}

/// Detect the machine's active LAN IPv4 address without sending any network packet.
#[allow(dead_code)]
pub fn detect_local_lan_ip() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

/// Parse `notesys://collab/<host>:<port>#<pin>` into `(addr, pin)`.
#[allow(dead_code)]
pub fn parse_session_ticket(ticket: &str) -> Result<(String, String), String> {
    let body = ticket
        .trim()
        .strip_prefix("notesys://collab/")
        .ok_or_else(|| "Ticket must start with `notesys://collab/`".to_owned())?;
    let (addr, pin) = body
        .split_once('#')
        .ok_or_else(|| "Ticket missing `#<pin>`".to_owned())?;
    if addr.trim().is_empty() || pin.trim().is_empty() {
        return Err("Ticket address and PIN cannot be empty".to_owned());
    }
    Ok((addr.trim().to_owned(), pin.trim().to_owned()))
}

/// Encode CRDT ops as a compact, portable JSON delta blob for zero-server BYO-Cloud async sync.
#[allow(dead_code)]
pub fn encode_crdt_delta_file(ops: &[CollabOp]) -> Result<Vec<u8>, String> {
    serde_json::to_vec(ops).map_err(|e| format!("CRDT delta encode failed: {e}"))
}

/// Decode a portable CRDT delta blob received via shared cloud storage (iCloud / OneDrive / Drive).
#[allow(dead_code)]
pub fn decode_crdt_delta_file(bytes: &[u8]) -> Result<Vec<CollabOp>, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("CRDT delta decode failed: {e}"))
}

impl Drop for LanCollabSession {
    fn drop(&mut self) {
        self.closed.store(true, std::sync::atomic::Ordering::Release);
    }
}

fn spawn_reader(
    stream: TcpStream,
    expected_pin: String,
    tx: mpsc::Sender<Vec<CollabOp>>,
    closed: Arc<std::sync::atomic::AtomicBool>,
) {
    let _ = std::thread::Builder::new().name("notesys-lan-peer".into()).spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            if closed.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(n) if n <= MAX_LINE_BYTES => {
                    if let Ok(batch) = serde_json::from_str::<WireBatch>(line.trim())
                        && batch.pin == expected_pin
                    {
                        let _ = tx.send(batch.ops);
                    }
                }
                Ok(_) => break,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => continue,
                Err(_) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::collab::{CollabDoc, CollabOpKind};
    use uuid::Uuid;

    #[test]
    fn lan_host_and_peer_converge_over_loopback_with_pin_verification() {
        let host = LanCollabSession::host(0, "4242").unwrap();
        let peer = LanCollabSession::join(&format!("127.0.0.1:{}", host.local_addr.port()), "4242").unwrap();
        let block = Uuid::new_v4();
        let mut doc_a = CollabDoc::new(Uuid::new_v4());
        let mut doc_b = CollabDoc::new(Uuid::new_v4());

        let op = doc_a.emit(CollabOpKind::SetBlockText { block_id: block, text: "LAN CRDT Sync".into() });
        peer.broadcast(vec![op]).unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let inc = host.poll_incoming();
            if !inc.is_empty() {
                doc_b.merge_remote(&inc);
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert_eq!(doc_b.materialize_block_text(block), Some("LAN CRDT Sync"));
    }
}
