//! Editing engine. This crate must not depend on GTK or any other GUI library.

pub mod block;
pub mod cells;
pub mod commands;
pub mod diff;
pub mod document;
pub mod encoding;
pub mod file;
pub mod hidden;
pub mod ops;
pub mod original;
pub mod search;
pub mod selection;
pub mod settings;
pub mod stats;
pub mod store;
#[cfg(test)]
mod testing;
pub mod text;
pub mod wrap;
