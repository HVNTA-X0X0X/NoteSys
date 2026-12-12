//! Lightweight, zero-dependency structured leveled logger for NoteSys.
//!
//! Controlled via `NOTESYS_LOG=off|error|warn|info|debug` (or `NOTESYS_TRACE_STARTUP=1`
//! to force `info` level during startup diagnostics).

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Off = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
}

fn active_level() -> LogLevel {
    static LEVEL: OnceLock<LogLevel> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        if std::env::var_os("NOTESYS_TRACE_STARTUP").is_some() {
            return LogLevel::Info;
        }
        match std::env::var("NOTESYS_LOG")
            .ok()
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("off" | "none" | "0") => LogLevel::Off,
            Some("error") => LogLevel::Error,
            Some("warn" | "warning") => LogLevel::Warn,
            Some("info") => LogLevel::Info,
            Some("debug" | "trace") => LogLevel::Debug,
            _ => {
                if cfg!(debug_assertions) {
                    LogLevel::Info
                } else {
                    LogLevel::Warn
                }
            }
        }
    })
}

pub fn emit(level: LogLevel, target: &str, args: std::fmt::Arguments<'_>) {
    let cur = active_level();
    if cur == LogLevel::Off || level > cur {
        return;
    }
    let tag = match level {
        LogLevel::Off => return,
        LogLevel::Error => "ERROR",
        LogLevel::Warn => "WARN ",
        LogLevel::Info => "INFO ",
        LogLevel::Debug => "DEBUG",
    };
    eprintln!("[{tag} {target}] {args}");
}

macro_rules! log_info {
    ($target:expr, $($arg:tt)*) => {
        $crate::logging::emit($crate::logging::LogLevel::Info, $target, format_args!($($arg)*))
    };
}

macro_rules! log_warn {
    ($target:expr, $($arg:tt)*) => {
        $crate::logging::emit($crate::logging::LogLevel::Warn, $target, format_args!($($arg)*))
    };
}

#[allow(unused_macros)]
macro_rules! log_error {
    ($target:expr, $($arg:tt)*) => {
        $crate::logging::emit($crate::logging::LogLevel::Error, $target, format_args!($($arg)*))
    };
}
