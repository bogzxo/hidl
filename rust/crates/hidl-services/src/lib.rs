//! What editors ask about HIDL, for a program that has it built in and over the language server protocol.
pub mod analysis;
pub mod live;
pub mod templates;
#[doc = include_str!("../../../../docs/agent/language/lsp.md")]
pub mod lsp;
pub use analysis::Analysis;
pub use lsp::{LspListener, LspServer, serve_lsp, serve_lsp_io, serve_lsp_tcp};
