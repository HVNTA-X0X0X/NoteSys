//! Cloud auto-save: every saved change to a note is pushed to the connected services in the
//! background, a couple of seconds after the last change (so writing does not trigger an upload per
//! stroke). Local saving is separate and always on; this only decides *when to sync* and what to show.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use uuid::Uuid;

/// Quiet time after the last change before a note is synced.
pub const DEBOUNCE: Duration = Duration::from_secs(2);
/// When a sync failed because the network is down, try again after this long.
pub const RETRY: Duration = Duration::from_secs(30);

/// What the status indicator says.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Nothing is connected: notes are saved on this computer only.
    SavedLocally,
    /// Changes are waiting for the quiet period or being uploaded.
    Syncing,
    /// Everything is up to date on these services.
    Synced(Vec<String>),
    /// The last attempt could not reach the service; it will retry.
    Offline,
    /// The service refused something (sign-in expired, quota ...).
    Error(String),
}

impl Status {
    pub fn text(&self) -> String {
        match self {
            Status::SavedLocally => "Saved locally".into(),
            Status::Syncing => "Syncing...".into(),
            Status::Synced(p) => format!("Synced to {} \u{2713}", p.join(" + ")),
            Status::Offline => "Offline".into(),
            Status::Error(e) => format!("Sync problem: {e}"),
        }
    }
}

#[derive(Debug, Default)]
pub struct AutoSync {
    /// note -> when it becomes due
    pending: HashMap<Uuid, Instant>,
    in_flight: usize,
    last_error: Option<(String, bool)>,
    last_ok: Option<Vec<String>>,
}

impl AutoSync {
    /// A note was saved: (re)start its quiet period.
    pub fn changed(&mut self, id: Uuid, now: Instant) {
        self.pending.insert(id, now + DEBOUNCE);
    }

    /// Notes whose quiet period is over (removed from the queue).
    pub fn take_due(&mut self, now: Instant) -> Vec<Uuid> {
        let due: Vec<Uuid> = self.pending.iter().filter(|(_, t)| **t <= now).map(|(id, _)| *id).collect();
        for id in &due {
            self.pending.remove(id);
        }
        due
    }

    /// Put notes back after a failed attempt.
    pub fn retry_later(&mut self, ids: &[Uuid], now: Instant) {
        for id in ids {
            self.pending.entry(*id).or_insert(now + RETRY);
        }
    }

    pub fn started(&mut self, n: usize) {
        self.in_flight += n;
    }

    pub fn finished(&mut self, ok: bool, offline: bool, message: &str, providers: Vec<String>) {
        self.in_flight = self.in_flight.saturating_sub(1);
        if ok {
            self.last_error = None;
            self.last_ok = Some(providers);
        } else {
            self.last_error = Some((message.to_string(), offline));
        }
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.pending.values().min().copied()
    }

    /// The indicator for `connected` provider names.
    pub fn status(&self, connected: &[String]) -> Status {
        if connected.is_empty() {
            return Status::SavedLocally;
        }
        if let Some((m, offline)) = &self.last_error {
            return if *offline { Status::Offline } else { Status::Error(m.clone()) };
        }
        if self.in_flight > 0 || !self.pending.is_empty() {
            return Status::Syncing;
        }
        Status::Synced(self.last_ok.clone().filter(|p| !p.is_empty()).unwrap_or_else(|| connected.to_vec()))
    }
}

/// Whether an error message means "could not reach the service" (as opposed to the service saying no).
pub fn is_offline_error(message: &str) -> bool {
    let m = message.to_lowercase();
    m.contains("network error") || m.contains("cannot connect") || m.contains("timed out") || m.contains("no answer") || m.contains("not connected to the browser")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_waits_two_quiet_seconds_and_further_changes_restart_the_wait() {
        let mut a = AutoSync::default();
        let (n1, n2) = (Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        a.changed(n1, t0);
        a.changed(n2, t0 + Duration::from_millis(500));
        assert!(a.take_due(t0 + Duration::from_millis(1900)).is_empty());
        a.changed(n1, t0 + Duration::from_millis(1900)); // edited again: restarts
        assert_eq!(a.take_due(t0 + Duration::from_millis(2600)), vec![n2]);
        assert!(a.take_due(t0 + Duration::from_millis(3000)).is_empty());
        assert_eq!(a.take_due(t0 + Duration::from_millis(3950)), vec![n1]);
        assert!(!a.has_pending());
    }

    #[test]
    fn the_indicator_follows_the_life_of_a_sync() {
        let mut a = AutoSync::default();
        let google = vec!["Google Drive".to_string()];
        assert_eq!(a.status(&[]).text(), "Saved locally");
        assert_eq!(a.status(&google).text(), "Synced to Google Drive \u{2713}");
        let t = Instant::now();
        a.changed(Uuid::new_v4(), t);
        assert_eq!(a.status(&google).text(), "Syncing...");
        let due = a.take_due(t + DEBOUNCE);
        a.started(due.len());
        assert_eq!(a.status(&google).text(), "Syncing...", "in flight");
        a.finished(true, false, "", google.clone());
        assert_eq!(a.status(&google).text(), "Synced to Google Drive \u{2713}");
        a.finished(false, true, "network error: x", google.clone());
        assert_eq!(a.status(&google).text(), "Offline");
        a.retry_later(&due, t);
        assert!(a.next_due().is_some_and(|d| d >= t + RETRY));
        a.finished(false, false, "sign-in problem: expired", google.clone());
        assert!(a.status(&google).text().starts_with("Sync problem"));
        a.take_due(t + RETRY + DEBOUNCE); // the retry came due and ran
        a.finished(true, false, "", vec!["Google Drive".into(), "OneDrive".into()]);
        assert_eq!(a.status(&google).text(), "Synced to Google Drive + OneDrive \u{2713}");
    }

    #[test]
    fn offline_is_told_apart_from_refusals() {
        assert!(is_offline_error("network error: connection refused"));
        assert!(!is_offline_error("sign-in problem: 401"));
        assert!(!is_offline_error("server answered 500"));
    }
}
