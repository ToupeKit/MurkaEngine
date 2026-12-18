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
//! Milestones M1–M4 implement expressions, variables, `if`/`while`/`for`, functions and
//! closures, lists, maps, strings, f-strings, ranges, the core library (`math`, `random`,
//! built-in methods, `Error`), classes with inheritance and `super`, type locks,
//! `try`/`catch`/`finally`/`throw`, the call depth limit, the script timeout, modules and
//! imports (§13), and the native interface for the engine (§24: engine classes and modules,
//! host objects, parts and host hooks, see [`vm::NativeClassDesc`]). M4.5 (part A) adds the
//! language forms of the engine API (`docs/engine-api.md` §20): camelCase core names,
//! statement-level calls without `()`, one-target multi-value lists, `.smooth` changes,
//! event handler tables, keywords as member names, and `global` variables. M4.5 (part B) adds
//! the [`ProjectIndex`] over every file of a project, known object and sound names, optional
//! `self`, the host's default base class, class-body property lines and callbacks that never
//! hide built-ins (see [`HostInfo`]). M4.6 adds fibers and `wait(seconds)`: the host spawns,
//! resumes and cancels fibers ([`Vm::spawn_call`], [`Vm::resume`], [`FiberResult`]).

#![forbid(unsafe_code)]

pub mod ast;
pub mod bytecode;
pub mod compiler;
mod corelib;
pub mod diagnostic;
pub mod docs;
pub mod heap;
pub mod io;
pub mod lexer;
pub mod lookalike;
pub mod map;
mod methods;
pub mod ops;
pub mod parser;
pub mod project;
mod resolver;
pub mod source;
mod stdlib;
pub mod token;
pub mod value;
pub mod vm;

pub use bytecode::{HandlerFilter, HandlerProto, LockType};
pub use compiler::{NameMeaning, NameUse, compile, compile_watching};
pub use diagnostic::{
    Diagnostic, MurkaError, ScriptError, Severity, TraceEntry, render_diagnostics,
};
pub use docs::{Doc, DocIndex, DocKind};
pub use heap::{GcConfig, HeapStats, NativeClassId, NativeHandle};
pub use io::{
    BufferSink, InputSource, LineInput, MemoryLoader, OutputSink, SourceLoader, StdinInput,
    StdoutSink,
};
pub use parser::{ParseOptions, parse, parse_with_options};
pub use project::ProjectIndex;
pub use resolver::{
    Arity, CallbackParams, CompileEnv, GlobalInfo, HandlerEvent, HostInfo, LiteralArgCheck,
    LiteralCheckFn, LiteralValue, NameDefiningCall, NameKind, NativeClassInfo, TypedLiteralFn,
    ValueRange,
};
pub use source::{SourceFile, SourceId, SourceLoc, SourceMap, Span};
pub use value::{GcRef, Value};
pub use vm::{
    CALLBACK_NAMES, EventHandler, FiberId, FiberOwner, FiberResult, HostNameHook, NativeClassDesc,
    NativeConstructFailed, NativeFn, NativeHooks, NativeMethod, NativeOp, NativeProperty,
    NativeRef, RootHandle, RuntimeError, Vm, VmConfig, WaitRequest,
};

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
