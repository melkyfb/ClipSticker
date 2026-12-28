//! Fonte de resumos do painel, sem dependência de toolkit (RFC §03).
//!
//! O painel nunca carrega conteúdo integral: pede resumos ao daemon e ativa um
//! item pelo ID. [`DaemonSource`] é a fonte de produção; [`StaticSource`] cobre
//! a partida sem daemon e os testes.

use crate::ipc_ui;
use clip_core::types::{ItemId, ItemSummary};
use std::path::{Path, PathBuf};

/// Uma linha da lista: resumo do daemon e, quando aplicável, o PNG em disco.
#[derive(Debug, Clone)]
pub struct Row {
    pub summary: ItemSummary,
    pub image_path: Option<PathBuf>,
}

impl Row {
    pub fn from_summary(summary: ItemSummary) -> Self {
        Self {
            summary,
            image_path: None,
        }
    }

    pub fn id(&self) -> ItemId {
        self.summary.id
    }
}

/// Fonte de resumos do painel.
pub trait PanelSource {
    fn rows(&self) -> Vec<Row>;
}

/// Fonte estática usada na partida sem daemon.
#[derive(Debug, Default, Clone)]
pub struct StaticSource {
    rows: Vec<Row>,
}

impl StaticSource {
    pub fn new(rows: Vec<Row>) -> Self {
        Self { rows }
    }
}

impl PanelSource for StaticSource {
    fn rows(&self) -> Vec<Row> {
        self.rows.clone()
    }
}

/// Fonte de produção: pede os resumos ao daemon e resolve o PNG em disco.
#[derive(Debug, Clone)]
pub struct DaemonSource {
    data_dir: PathBuf,
    socket: PathBuf,
    fallback: Vec<ItemSummary>,
}

impl DaemonSource {
    /// Fonte ligada ao socket da sessão corrente.
    pub fn new(data_dir: PathBuf, fallback: Vec<ItemSummary>) -> Self {
        Self {
            data_dir,
            socket: clip_daemon::ipc::socket_path(),
            fallback,
        }
    }

    /// Fonte com socket explícito. Os testes usam um caminho inexistente para
    /// não depender de um daemon rodando na máquina.
    pub fn with_socket(data_dir: PathBuf, socket: PathBuf, fallback: Vec<ItemSummary>) -> Self {
        Self {
            data_dir,
            socket,
            fallback,
        }
    }

    /// Diretório de dados padrão (`XDG_DATA_HOME/clipsticker`).
    pub fn default_data_dir() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"))
            .join("clipsticker")
    }

    /// Caminho do PNG de um resumo: o repositório grava em `images/<sha256>.png`.
    pub fn image_path(&self, summary: &ItemSummary) -> Option<PathBuf> {
        let relative = summary.image_path.as_deref()?;
        Some(self.data_dir.join(relative))
    }
}

impl PanelSource for DaemonSource {
    fn rows(&self) -> Vec<Row> {
        let summaries = ipc_ui::list_from(&self.socket).unwrap_or_else(|_| self.fallback.clone());
        summaries
            .iter()
            .map(|summary| Row {
                image_path: self.image_path(summary),
                summary: summary.clone(),
            })
            .collect()
    }
}

/// Diretório de dados a partir de `XDG_DATA_HOME`, usado na superfície GTK.
pub fn data_dir_from(env_home: Option<&Path>, xdg_data_home: Option<&Path>) -> PathBuf {
    match xdg_data_home {
        Some(dir) => dir.join("clipsticker"),
        None => match env_home {
            Some(home) => home.join(".local").join("share").join("clipsticker"),
            None => PathBuf::from("clipsticker"),
        },
    }
}
