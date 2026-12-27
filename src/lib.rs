//! Core library for nbspec: notebook-first spec-driven development.
//!
//! Exposes change operations behind a library boundary so that the CLI
//! binary and the planned MCP surface are both thin wrappers over the
//! same core functions.

pub mod archives;
pub mod changes;
pub mod cli;
pub mod configuration;
pub mod delta_apply;
pub mod extension;
pub mod extension_windows;
pub mod extension_windows_resolve;
pub mod extension_windows_spawn;
pub mod format;
pub mod git_env;
pub mod grammar;
pub mod interchange;
pub mod interpretations;
pub mod mcp;
pub mod merge_plan;
pub mod merge_refusals;
pub mod merge_targets;
pub mod merging;
pub mod operations;
pub mod provenance;
pub mod rendering;
pub mod retirement;
pub mod reviews;
pub mod section_apply;
pub mod section_grammar;
pub mod span_edits;
pub mod structure_binding;
pub mod structure_layout;
pub mod structures;
pub mod validation;
pub mod worknotes;
