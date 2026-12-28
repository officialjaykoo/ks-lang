//! Semantic analysis and typed HIR for KS-Lang.

pub mod access;
pub mod check;
pub mod comptime;
pub mod derive;
mod effects;
pub mod hir;
mod iter_index;
pub mod lang;
pub mod loader;
pub mod parallel;
mod std_index;

pub use check::{
    check_module, check_modules, check_modules_by_bounds, check_modules_timed, check_modules_with_accesses, name_suggestion, prelude_files, prelude_source, sort_errors, std_module_names, std_path, Failure, ModuleError, Rest,
    SemaError, SemaTimings, SourceModule,
};
pub use effects::{arg_may_exit, arg_may_write, may_exit, may_write, place_may_exit, place_may_write};
pub use hir::*;
pub use std_index::{is_in_std, STD_START};
pub use loader::{
    into_source_modules, load_program, load_program_with_overrides, LoadError, LoadedFile,
};
