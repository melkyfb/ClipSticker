//! Adaptador X11 do ClipSticker (RFC §04).
//!
//! A classificação de capacidades é pura e testável: cada extensão habilita
//! apenas a capacidade que comprova. Leitura e publicação dependem de ser dono
//! da seleção, não de uma extensão, e por isso não são reivindicadas aqui.

pub mod backend;

pub use backend::{probe_capabilities, X11Backend};
