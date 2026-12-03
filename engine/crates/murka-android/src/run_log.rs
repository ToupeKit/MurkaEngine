//! The log of an editor run (`docs/ARCHITECTURE.md` §13.1, §6.4): the game's `print` output,
//! the engine's messages and the error that stopped the game, written by the `:game` process
//! into a file the editor reads when the game closes (its console keeps them). A file needs
//! no live connection between the processes and survives a crash of the game process: every
//! record is written through at once.
//!
//! Format, one record per line: `<kind>\t<text>`, the text escaped so that it stays on one
//! line (`\\`, `\n`, `\r`, `\t`). Kinds:
//!
//! | kind    | text |
//! |---------|------|
//! | `start` | engine version |
//! | `out`   | a piece of `print` output (pieces are joined; newlines are in the text) |
//! | `log`   | one engine message (errors, warnings, notes) |
//! | `error` | the error that stopped the game, as JSON ([`crate::error_report`]) |
//! | `end`   | the game closed normally |
//!
//! The editor's reader is `RunLog.kt` (`com.kbs.murkaengine.editor.workspace`).

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::rc::Rc;

use murka_core::OutputSink;

use crate::logcat::LogcatSink;

/// A runaway `print` loop must not fill the phone's storage: output beyond this is dropped
/// (one `log` record says so).
pub const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

/// Escapes a record's text so it fits on one line.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// One record line (with its newline).
pub fn record(kind: &str, text: &str) -> String {
    format!("{kind}\t{}\n", escape(text))
}

/// Appends records to the run log file.
pub struct RunLog {
    out: Box<dyn Write>,
    written: u64,
    truncated: bool,
}

impl RunLog {
    /// Opens (and empties) the log file.
    pub fn create(path: &Path) -> std::io::Result<RunLog> {
        let file: File = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)?;
        Ok(RunLog::new(Box::new(file)))
    }

    /// A log over any writer (tests).
    pub fn new(out: Box<dyn Write>) -> RunLog {
        RunLog {
            out,
            written: 0,
            truncated: false,
        }
    }

    /// Writes one record. Write errors are ignored: the log is a convenience, the game
    /// goes on without it (logcat has everything too).
    pub fn write(&mut self, kind: &str, text: &str) {
        // `error` and `end` records always get through: the editor needs them most.
        let essential = kind == "error" || kind == "end";
        if self.truncated && !essential {
            return;
        }
        let line = record(kind, text);
        let size = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if !essential && self.written.saturating_add(size) > MAX_LOG_BYTES {
            self.truncated = true;
            let note = record(
                "log",
                "warning: the log is too long; the rest of this run is only in logcat",
            );
            let _ = self.out.write_all(note.as_bytes());
            let _ = self.out.flush();
            return;
        }
        if self.out.write_all(line.as_bytes()).is_ok() {
            self.written = self.written.saturating_add(size);
        }
        let _ = self.out.flush();
    }
}

/// A run log shared by the output sink (owned by the game) and the JNI layer.
pub type SharedRunLog = Rc<RefCell<RunLog>>;

/// The game's `print` output: to logcat and, in editor runs, to the run log.
pub struct GameOutput {
    logcat: LogcatSink,
    run_log: Option<SharedRunLog>,
}

impl GameOutput {
    pub fn new(run_log: Option<SharedRunLog>) -> GameOutput {
        GameOutput {
            logcat: LogcatSink::new(),
            run_log,
        }
    }
}

impl OutputSink for GameOutput {
    fn write(&mut self, text: &str) {
        self.logcat.write(text);
        if let Some(log) = &self.run_log {
            log.borrow_mut().write("out", text);
        }
    }

    fn flush(&mut self) {
        self.logcat.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer whose bytes the test can read afterwards.
    #[derive(Clone, Default)]
    struct Buffer(Rc<RefCell<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Buffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.borrow().clone()).unwrap()
        }
    }

    #[test]
    fn records_stay_on_one_line() {
        assert_eq!(escape("a\\b\nc\td\r"), "a\\\\b\\nc\\td\\r");
        assert_eq!(record("out", "Score: 1\n"), "out\tScore: 1\\n\n");
        assert_eq!(record("log", "кот"), "log\tкот\n");
    }

    #[test]
    fn output_goes_to_the_run_log() {
        let buffer = Buffer::default();
        let log = Rc::new(RefCell::new(RunLog::new(Box::new(buffer.clone()))));
        log.borrow_mut().write("start", "0.1.0");
        let mut out = GameOutput::new(Some(log.clone()));
        out.write("hello\n");
        out.flush();
        log.borrow_mut().write("end", "");
        assert_eq!(buffer.text(), "start\t0.1.0\nout\thello\\n\nend\t\n");
        // Without a run log (exported games) only logcat gets the output.
        GameOutput::new(None).write("x\n");
    }

    #[test]
    fn long_logs_are_cut_but_keep_the_error() {
        let buffer = Buffer::default();
        let mut log = RunLog::new(Box::new(buffer.clone()));
        let chunk = "x".repeat(1024 * 1024);
        for _ in 0..6 {
            log.write("out", &chunk);
        }
        log.write("out", "lost");
        log.write("error", "{\"message\":\"m\"}");
        let text = buffer.text();
        assert!(text.len() < 5 * 1024 * 1024);
        assert!(text.contains("the log is too long"));
        assert!(!text.contains("lost"));
        assert!(text.ends_with("error\t{\"message\":\"m\"}\n"));
    }

    #[test]
    fn creates_and_empties_the_file() {
        let dir = std::env::temp_dir().join(format!("murka-runlog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("run.log");
        std::fs::write(&path, "old\n").unwrap();
        let mut log = RunLog::create(&path).unwrap();
        log.write("start", "v");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "start\tv\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn escape_roundtrips_through_the_documented_rules() {
        // Everything that could break a record is escaped; plain text is untouched.
        let nasty = "a\\n literal\nreal\r\n\ttab \u{2028} кот 🐱";
        let e = escape(nasty);
        assert!(!e.contains('\n') && !e.contains('\r') && !e.contains('\t'));
        assert_eq!(escape(""), "");
        assert_eq!(record("out", ""), "out\t\n");
    }

    #[test]
    fn one_giant_record_is_cut_but_error_and_end_still_arrive() {
        let buffer = Buffer::default();
        let mut log = RunLog::new(Box::new(buffer.clone()));
        log.write("start", "v");
        log.write("out", &"y".repeat(5 * 1024 * 1024));
        log.write("out", "after");
        log.write("log", "after too");
        log.write("error", "{}");
        log.write("end", "");
        let text = buffer.text();
        assert!(text.len() < 1024, "{} bytes", text.len());
        assert_eq!(text.matches("the log is too long").count(), 1);
        assert!(!text.contains("after"));
        assert!(text.ends_with("error\t{}\nend\t\n"), "{text}");
    }

    #[test]
    fn exactly_at_the_limit_is_accepted() {
        let buffer = Buffer::default();
        let mut log = RunLog::new(Box::new(buffer.clone()));
        // "out\t" + text + "\n" = MAX bytes exactly.
        let n = usize::try_from(MAX_LOG_BYTES).unwrap() - 5;
        log.write("out", &"z".repeat(n));
        assert_eq!(buffer.text().len() as u64, MAX_LOG_BYTES);
        assert!(!buffer.text().contains("too long"));
        log.write("out", "x");
        assert!(buffer.text().contains("too long"));
    }

    #[test]
    fn a_failing_writer_never_panics() {
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("disk full"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Err(std::io::Error::other("disk full"))
            }
        }
        let mut log = RunLog::new(Box::new(Broken));
        for _ in 0..10 {
            log.write("out", "x");
        }
        log.write("error", "{}");
    }

    #[test]
    fn create_fails_cleanly_in_a_missing_folder() {
        let path = std::env::temp_dir().join("murka-no-such-dir-xyz/run.log");
        assert!(RunLog::create(&path).is_err());
    }
}
