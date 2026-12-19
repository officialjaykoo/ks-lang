//! Semantic analysis and typed HIR for KS-Lang.

pub mod check;
pub mod comptime;
pub mod derive;
pub mod hir;
pub mod loader;

pub use check::{
    check_module, check_modules, prelude_files, prelude_source, ModuleError, SemaError,
    SourceModule,
};
pub use hir::*;
pub use loader::{into_source_modules, load_program, LoadError, LoadedFile};
