//! MurkaPL: lexer, parser, AST, resolver, bytecode compiler, VM, GC and core library.
//!
//! Knows nothing about the engine (nodes, files on disk, GL); sources are loaded through the
//! [`SourceLoader`] trait, `print` writes to an [`OutputSink`] and `input` reads from an
//! [`InputSource`]. See `docs/murkapl.md`.
//!
//! Pipeline: [`lexer::tokenize`] → [`parse`] → [`ast::Module`] → [`compile`] (driving the
//! resolver) → [`bytecode::ModuleProto`] → [`Vm`].
//!
//! ```
//! use murka_lang::{BufferSink, Vm, VmConfig};
//!
//! let mut vm: Vm<()> = Vm::new(VmConfig::default());
//! let out = BufferSink::new();
//! vm.set_output(Box::new(out.clone()));
//! vm.run_source(&mut (), "hello.murka", "print(\"hello\", 6 * 7)").unwrap();
//! assert_eq!(out.contents(), "hello 42\n");
//! ```
//!
//! Milestones M1–M3 implement expressions, variables, `if`/`while`/`for`, functions and
//! closures, lists, maps, strings, f-strings, ranges, the core library (`math`, `random`,
//! built-in methods, `Error`), classes with inheritance and `super`, type locks,
//! `try`/`catch`/`finally`/`throw`, the call depth limit and the script timeout. Imports
//! (M4) parse but are reported as "not supported yet".

#![forbid(unsafe_code)]

pub mod ast;
pub mod bytecode;
pub mod compiler;
mod corelib;
pub mod diagnostic;
pub mod heap;
pub mod io;
pub mod lexer;
pub mod map;
mod methods;
pub mod ops;
pub mod parser;
mod resolver;
pub mod source;
mod stdlib;
pub mod token;
pub mod value;
pub mod vm;

pub use compiler::compile;
pub use diagnostic::{
    Diagnostic, MurkaError, ScriptError, Severity, TraceEntry, render_diagnostics,
};
pub use heap::{GcConfig, HeapStats};
pub use io::{
    BufferSink, InputSource, LineInput, MemoryLoader, OutputSink, SourceLoader, StdinInput,
    StdoutSink,
};
pub use parser::parse;
pub use resolver::CompileEnv;
pub use source::{SourceFile, SourceId, SourceLoc, SourceMap, Span};
pub use value::{GcRef, Value};
pub use vm::{CALLBACK_NAMES, NativeFn, RootHandle, RuntimeError, Vm, VmConfig};

/// Version of this crate (shared by the whole workspace).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver_triple() {
        let parts: Vec<&str> = VERSION.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.parse::<u32>().is_ok()));
    }
}
