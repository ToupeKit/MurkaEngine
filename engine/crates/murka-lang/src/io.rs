//! Host-provided I/O: where module sources come from and where `print` writes
//! (`docs/murkapl.md` §17, §23). `murka-lang` never touches the file system itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write as _;
use std::rc::Rc;

/// Loads module sources by path. The engine plugs in its virtual file system, the CLI reads
/// files, tests use [`MemoryLoader`].
pub trait SourceLoader {
    /// Returns the source text of `path`, or a message such as "file not found".
    fn load(&mut self, path: &str) -> Result<String, String>;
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
            .ok_or_else(|| "file not found".to_owned())
    }
}

/// Receives the text written by `print` (each call ends with a newline).
pub trait OutputSink {
    fn write(&mut self, text: &str);
}

/// Writes to the process's standard output.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdoutSink;

impl OutputSink for StdoutSink {
    fn write(&mut self, text: &str) {
        // A closed stdout (for example a broken pipe) must not crash the VM.
        let _ = std::io::stdout().write_all(text.as_bytes());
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
