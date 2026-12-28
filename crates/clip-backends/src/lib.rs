//! Contratos de plataforma e adaptador determinístico para testes.

pub mod mock;
pub mod traits;

pub use traits::{AnchorProvider, BackendSet, ClipboardProvider, PasteInjector};
