//! Tipos de domínio compartilhados por núcleo, daemon, UI e adaptadores.

use serde::{Deserialize, Serialize};

pub type ItemId = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentType {
    Text,
    Image,
}

impl ContentType {
    pub fn as_str(self) -> &'static str {
        match self {
            ContentType::Text => "text",
            ContentType::Image => "image",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardPayload {
    Text(String),
    Image {
        bytes: Vec<u8>,
        width: u32,
        height: u32,
    },
}

impl ClipboardPayload {
    pub fn content_type(&self) -> ContentType {
        match self {
            ClipboardPayload::Text(_) => ContentType::Text,
            ClipboardPayload::Image { .. } => ContentType::Image,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        match self {
            ClipboardPayload::Text(text) => text.as_bytes(),
            ClipboardPayload::Image { bytes, .. } => bytes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    pub content_type: ContentType,
    pub text_content: Option<String>,
    pub image_path: Option<String>,
    pub content_hash: String,
    pub is_pinned: bool,
    pub created_at: i64,
    pub last_used_at: i64,
    pub use_seq: i64,
    /// Falso quando o PNG referenciado não está presente em disco.
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSummary {
    pub id: ItemId,
    pub content_type: ContentType,
    /// Prévia curta para a lista; a ativação sempre usa o conteúdo integral.
    pub preview: String,
    /// Caminho relativo do PNG em `images/`, para miniaturas; `None` em texto.
    pub image_path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub is_pinned: bool,
    pub created_at: i64,
    pub last_used_at: i64,
    pub use_seq: i64,
    pub available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub monitor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorSource {
    AtSpiCaret,
    Pointer,
    OutputCenter,
    Compositor,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub monitor: Option<String>,
    pub rect: Rect,
    pub source: AnchorSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub overlaps_anchor: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OfferId(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardEvent {
    Offer {
        mime_types: Vec<String>,
        generation: u64,
    },
    Empty {
        generation: u64,
    },
    Disconnected {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl Shortcut {
    pub fn ctrl_v() -> Self {
        Self {
            ctrl: true,
            shift: false,
            alt: false,
            key: "v".into(),
        }
    }

    pub fn ctrl_shift_v() -> Self {
        Self {
            ctrl: true,
            shift: true,
            alt: false,
            key: "v".into(),
        }
    }
}

/// Destino verificado; expira na troca de foco ou por tempo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedTarget {
    pub app_id: String,
    pub issued_at_ms: i64,
    pub expires_at_ms: i64,
}

impl VerifiedTarget {
    pub fn is_valid_at(&self, now_ms: i64) -> bool {
        now_ms < self.expires_at_ms
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub background_read: bool,
    pub publish: bool,
    pub layer_shell: bool,
    pub anchor: bool,
    pub paste: bool,
    pub global_pointer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendError {
    MissingResource,
    PermissionDenied,
    Timeout,
    InvalidOffer,
    ConnectionLost,
    Storage(String),
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for BackendError {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PasteMode {
    #[default]
    Copy,
    Auto,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorMode {
    #[default]
    Auto,
    Caret,
    Pointer,
    Center,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnknownSourcePolicy {
    Skip,
    #[default]
    SkipIfFiltered,
    Allow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub capabilities: Capabilities,
    pub paused: bool,
    pub pinned_count: usize,
    pub recent_count: usize,
    pub last_error_class: Option<String>,
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "versão: {}", self.version)?;
        writeln!(f, "pausado: {}", if self.paused { "sim" } else { "não" })?;
        writeln!(
            f,
            "fixados: {} · recentes: {}",
            self.pinned_count, self.recent_count
        )?;
        writeln!(
            f,
            "capacidades: leitura={} publicar={} camada={} âncora={} colar={} ponteiro_global={}",
            self.capabilities.background_read,
            self.capabilities.publish,
            self.capabilities.layer_shell,
            self.capabilities.anchor,
            self.capabilities.paste,
            self.capabilities.global_pointer
        )?;
        match &self.last_error_class {
            Some(class) => writeln!(f, "último erro: {class}"),
            None => writeln!(f, "último erro: nenhum"),
        }
    }
}
