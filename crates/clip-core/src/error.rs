//! Erros do núcleo.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("configuração inválida em {key}: {reason}")]
    InvalidKey { key: String, reason: String },
    #[error("TOML inválido: {0}")]
    InvalidToml(String),
    #[error("não foi possível ler {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("imagem PNG inválida: {0}")]
    InvalidPng(String),
    #[error("limite excedido: {0}")]
    LimitExceeded(String),
}
