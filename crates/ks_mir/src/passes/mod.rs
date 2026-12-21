//! MIR analysis and transformation passes.
//!
//! Hosts flow-sensitive bounds analysis & loop-versioning planning (`bounds`),
//! and serves as the extension point for future CFG/copy/async passes.

pub mod bounds;
