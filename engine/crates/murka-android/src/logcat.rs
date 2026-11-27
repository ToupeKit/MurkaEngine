//! Logcat output: script `print` output under the tag `MurkaGame`, engine messages (errors,
//! warnings, lifecycle) under `Murka`. Read them with
//! `adb logcat -s MurkaGame:V Murka:V`.
//!
//! On the desktop (unit tests) the lines go to stderr.

use murka_core::OutputSink;

/// Tag of the game's own output (`print`).
pub const GAME_TAG: &str = "MurkaGame";
/// Tag of the engine's messages.
pub const ENGINE_TAG: &str = "Murka";

/// Android log priorities (`android/log.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Priority {
    Info = 4,
    Warn = 5,
    Error = 6,
}

/// Logcat keeps about 4 KB per entry; longer lines are split.
const MAX_ENTRY: usize = 4000;

/// Writes one message (split into lines; no line is lost or merged).
pub fn write(priority: Priority, tag: &str, text: &str) {
    for line in text.lines() {
        for chunk in split_utf8(line, MAX_ENTRY) {
            write_entry(priority, tag, chunk);
        }
    }
}

/// A log line from the player's log: warnings, errors and plain notes (such as the GL
/// context description) are told apart by their text.
pub fn write_engine_message(text: &str) {
    let priority = if text.starts_with("warning:") || text.contains(": warning:") {
        Priority::Warn
    } else if text.contains("error") {
        Priority::Error
    } else {
        Priority::Info
    };
    write(priority, ENGINE_TAG, text);
}

pub fn info(text: &str) {
    write(Priority::Info, ENGINE_TAG, text);
}

/// Splits at char boundaries into pieces of at most `max` bytes (an empty line stays one
/// empty piece).
fn split_utf8(mut s: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    while s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        out.push(&s[..cut]);
        s = &s[cut..];
    }
    out.push(s);
    out
}

#[cfg(target_os = "android")]
fn write_entry(priority: Priority, tag: &str, line: &str) {
    use std::ffi::CString;
    // Interior NULs would end the C string early; logcat shows them as nothing anyway.
    let tag = CString::new(tag.replace('\0', "")).unwrap_or_default();
    let text = CString::new(line.replace('\0', "")).unwrap_or_default();
    // SAFETY: both pointers are valid NUL-terminated strings for the duration of the call.
    unsafe {
        crate::android::ffi::__android_log_write(priority as i32, tag.as_ptr(), text.as_ptr());
    }
}

#[cfg(not(target_os = "android"))]
fn write_entry(priority: Priority, tag: &str, line: &str) {
    eprintln!("{priority:?}/{tag}: {line}");
}

/// The script output (`print`): collects text until a newline and logs whole lines.
#[derive(Debug, Default)]
pub struct LogcatSink {
    pending: String,
}

impl LogcatSink {
    pub fn new() -> Self {
        LogcatSink::default()
    }

    /// The complete lines of `text` (after what was pending), keeping the unfinished rest.
    fn take_lines(&mut self, text: &str) -> Vec<String> {
        self.pending.push_str(text);
        let Some(end) = self.pending.rfind('\n') else {
            return Vec::new();
        };
        let rest = self.pending.split_off(end + 1);
        let done = std::mem::replace(&mut self.pending, rest);
        done.lines().map(str::to_owned).collect()
    }
}

impl OutputSink for LogcatSink {
    fn write(&mut self, text: &str) {
        for line in self.take_lines(text) {
            write(
                Priority::Info,
                GAME_TAG,
                if line.is_empty() { " " } else { &line },
            );
        }
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            write(Priority::Info, GAME_TAG, &line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sink_logs_whole_lines() {
        let mut s = LogcatSink::new();
        assert!(s.take_lines("Score: ").is_empty());
        assert_eq!(s.take_lines("1\nnext\n\nhalf"), ["Score: 1", "next", ""]);
        assert_eq!(s.pending, "half");
        assert_eq!(s.take_lines(" done\n"), ["half done"]);
        assert!(s.pending.is_empty());
    }

    #[test]
    fn long_lines_split_at_char_boundaries() {
        assert_eq!(split_utf8("", 4), [""]);
        assert_eq!(split_utf8("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        // "ж" is two bytes: never cut in half.
        assert_eq!(split_utf8("жжж", 3), ["ж", "ж", "ж"]);
    }
}
