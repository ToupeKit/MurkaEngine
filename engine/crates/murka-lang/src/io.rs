//! Host-provided I/O: where module sources come from, where `print` writes and where
//! `input` reads (`docs/murkapl.md` §14, §17, §23). `murka-lang` never touches the file
//! system itself.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::rc::Rc;

/// Loads module sources by path. The engine plugs in its virtual file system, the CLI reads
/// files from a project folder, tests use [`MemoryLoader`].
///
/// Paths are **project-relative**: `/`-separated, without `.` or `..` segments and without a
/// leading `/` (the VM normalizes import paths before it asks, `docs/murkapl.md` §13.2), for
/// example `"scripts/enemy.murka"`. A path is also the module's identity.
pub trait SourceLoader {
    /// Returns the source text of `path`, or a message such as "file not found".
    fn load(&mut self, path: &str) -> Result<String, String>;

    /// True if a source file exists at `path`. Used to resolve imports (which directory,
    /// which extension). The default tries to load it.
    fn exists(&mut self, path: &str) -> bool {
        self.load(path).is_ok()
    }

    /// The name diagnostics and traces show for `path` (for example the path as the user
    /// would type it in a shell). Defaults to `path` itself.
    fn display_name(&self, path: &str) -> String {
        path.to_owned()
    }

    /// Every source file of the project (project-relative paths, `.murka` and `.mpl`), for
    /// the project index (`docs/engine-api.md` §20 L1): classes, globals and known names of
    /// files that are not imported. The default lists nothing; then only the modules that
    /// are compiled together are known to each other.
    fn list(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// Sources kept in memory, keyed by path.
#[derive(Clone, Debug, Default)]
pub struct MemoryLoader {
    files: HashMap<String, String>,
}

impl MemoryLoader {
    pub fn new() -> Self {
        MemoryLoader::default()
    }

    pub fn insert(&mut self, path: impl Into<String>, text: impl Into<String>) {
        self.files.insert(path.into(), text.into());
    }
}

impl SourceLoader for MemoryLoader {
    fn load(&mut self, path: &str) -> Result<String, String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| murka_i18n::t!(LangImportFileNotFound))
    }

    fn exists(&mut self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    fn list(&mut self) -> Vec<String> {
        let mut paths: Vec<String> = self.files.keys().cloned().collect();
        paths.sort_unstable();
        paths
    }
}

/// Receives the text written by `print` (each call ends with a newline) and by the prompt of
/// `input` (no newline; followed by [`OutputSink::flush`]).
pub trait OutputSink {
    fn write(&mut self, text: &str);

    /// Makes everything written so far visible (for example before waiting for input).
    fn flush(&mut self) {}
}

/// Writes to the process's standard output.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdoutSink;

impl OutputSink for StdoutSink {
    fn write(&mut self, text: &str) {
        // A closed stdout (for example a broken pipe) must not crash the VM.
        let _ = std::io::stdout().write_all(text.as_bytes());
    }

    fn flush(&mut self) {
        let _ = std::io::stdout().flush();
    }
}

/// Collects output in a shared buffer; clone it before handing it to the VM to read it later.
#[derive(Clone, Debug, Default)]
pub struct BufferSink(Rc<RefCell<String>>);

impl BufferSink {
    pub fn new() -> Self {
        BufferSink::default()
    }

    /// Everything written so far.
    pub fn contents(&self) -> String {
        self.0.borrow().clone()
    }

    /// Returns and clears the buffer.
    pub fn take(&self) -> String {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

impl OutputSink for BufferSink {
    fn write(&mut self, text: &str) {
        self.0.borrow_mut().push_str(text);
    }
}

/// Supplies the lines read by `input()`. The CLI reads standard input; the editor console
/// will provide its own; tests use [`LineInput`].
pub trait InputSource {
    /// The next line without its line ending (`\n` or `\r\n`), or `None` at the end of
    /// the input.
    fn read_line(&mut self) -> Option<String>;
}

/// Reads lines from the process's standard input.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdinInput;

impl InputSource for StdinInput {
    fn read_line(&mut self) -> Option<String> {
        read_line_lossy(&mut std::io::stdin().lock())
    }
}

/// Reads one line as bytes and decodes it lossily (invalid UTF-8 becomes U+FFFD), so a bad
/// line does not end the input. `None` only at the end of the input or on an I/O error.
fn read_line_lossy<R: std::io::BufRead>(reader: &mut R) -> Option<String> {
    let mut bytes = Vec::new();
    match reader.read_until(b'\n', &mut bytes) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(strip_line_ending(
            String::from_utf8_lossy(&bytes).into_owned(),
        )),
    }
}

/// Lines given up front (scripted input for tests and tools).
#[derive(Clone, Debug, Default)]
pub struct LineInput {
    lines: VecDeque<String>,
}

impl LineInput {
    pub fn new<I, S>(lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        LineInput {
            lines: lines.into_iter().map(Into::into).collect(),
        }
    }
}

impl InputSource for LineInput {
    fn read_line(&mut self) -> Option<String> {
        self.lines.pop_front().map(strip_line_ending)
    }
}

fn strip_line_ending(mut line: String) -> String {
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_input_strips_line_endings_and_ends() {
        let mut input = LineInput::new(["a", "b\r\n", "c\n", ""]);
        assert_eq!(input.read_line().as_deref(), Some("a"));
        assert_eq!(input.read_line().as_deref(), Some("b"));
        assert_eq!(input.read_line().as_deref(), Some("c"));
        assert_eq!(input.read_line().as_deref(), Some(""));
        assert_eq!(input.read_line(), None);
    }

    #[test]
    fn invalid_utf8_is_decoded_lossily_and_input_continues() {
        let mut reader: &[u8] = b"ab\xFF\xFEc\r\nnext\n\xC3";
        assert_eq!(
            read_line_lossy(&mut reader).as_deref(),
            Some("ab\u{FFFD}\u{FFFD}c")
        );
        assert_eq!(read_line_lossy(&mut reader).as_deref(), Some("next"));
        assert_eq!(read_line_lossy(&mut reader).as_deref(), Some("\u{FFFD}"));
        assert_eq!(read_line_lossy(&mut reader), None);
    }
}
