//! Generation-bound request keys and bounded per-frame installation budgets.

use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RequestKey {
    pub document: u128,
    pub revision: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Install,
    Stale,
    Defer,
    Split,
}

#[derive(Clone, Copy, Debug)]
pub struct InstallBudget {
    max_bytes: usize,
    bytes_left: usize,
    items_left: usize,
    time_limit: Duration,
}

impl InstallBudget {
    pub fn new(max_bytes: usize, max_items: usize, time_limit: Duration) -> Self {
        Self {
            max_bytes,
            bytes_left: max_bytes,
            items_left: max_items,
            time_limit,
        }
    }

    pub fn admit(
        &mut self,
        active: Option<RequestKey>,
        completion: RequestKey,
        bytes: usize,
        elapsed: Duration,
    ) -> Admission {
        if active != Some(completion) {
            return Admission::Stale;
        }
        if bytes > self.max_bytes {
            return Admission::Split;
        }
        if self.items_left == 0 || bytes > self.bytes_left || elapsed >= self.time_limit {
            return Admission::Defer;
        }
        self.items_left -= 1;
        self.bytes_left -= bytes;
        Admission::Install
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_and_oversize_work_does_not_consume_the_frame_budget() {
        let valid = RequestKey { document: 1, revision: 3, generation: 4 };
        let stale = RequestKey { generation: 2, ..valid };
        let time = Duration::from_millis(2);
        let mut budget = InstallBudget::new(128, 2, time);
        assert_eq!(budget.admit(Some(valid), stale, 16, Duration::ZERO), Admission::Stale);
        assert_eq!(budget.admit(Some(valid), valid, 256, Duration::ZERO), Admission::Split);
        assert_eq!(budget.admit(Some(valid), valid, 16, time), Admission::Defer);
        assert_eq!(budget.admit(Some(valid), valid, 96, Duration::ZERO), Admission::Install);
        assert_eq!(budget.admit(Some(valid), valid, 64, Duration::ZERO), Admission::Defer);
        assert_eq!(budget.admit(Some(valid), valid, 32, Duration::ZERO), Admission::Install);
        assert_eq!(budget.admit(Some(valid), valid, 0, Duration::ZERO), Admission::Defer);
    }
}
