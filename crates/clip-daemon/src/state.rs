//! Núcleo testável do daemon: geração, fila serializada, pausa e ativação (RFC §05–§07).

use clip_backends::traits::BackendSet;
use clip_core::config::Config;
use clip_core::db::{Repository, StorageError};
use clip_core::policy::{is_terminal, should_capture};
use clip_core::types::{
    Capabilities, ClipboardPayload, ItemId, ItemSummary, OfferId, PasteMode, Shortcut, Status,
    VerifiedTarget,
};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineResponse {
    Ignored,
    Captured {
        id: ItemId,
        summaries: Vec<ItemSummary>,
    },
    State {
        open: bool,
    },
    Published {
        offer: OfferId,
        pasted: bool,
    },
    Status(Status),
    Cleared,
    Error(String),
}

pub struct Engine {
    repo: Repository,
    config: Config,
    backend: Arc<Mutex<Box<dyn BackendSet + Send>>>,
    paused: bool,
    generation: u64,
    /// Mesmo valor de `generation` acessível à thread de captura sem bloquear o motor.
    epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    panel_open: bool,
    own_offers: HashSet<OfferId>,
    activation_pending: bool,
    verified_target: Option<VerifiedTarget>,
    last_error_class: Option<String>,
}

impl Engine {
    pub fn new(repo: Repository, config: Config, backend: Box<dyn BackendSet + Send>) -> Self {
        // RFC §08: a pausa é persistente entre reinícios.
        let paused = read_pause_marker(&repo);
        Self {
            repo,
            config,
            backend: Arc::new(Mutex::new(backend)),
            paused,
            generation: 1,
            epoch: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1)),
            panel_open: false,
            own_offers: HashSet::new(),
            activation_pending: false,
            verified_target: None,
            last_error_class: None,
        }
    }

    /// Inicia pausado quando a configuração é inválida, registrando a chave sem
    /// ignorar nenhuma restrição de privacidade (RFC §07).
    pub fn new_paused(
        repo: Repository,
        config: Config,
        backend: Box<dyn BackendSet + Send>,
        config_error: String,
    ) -> Self {
        let mut engine = Self::new(repo, config, backend);
        engine.paused = true;
        engine.last_error_class = Some(config_error);
        engine
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Alça do contador de geração/época para a thread que lê o backend.
    pub fn epoch_handle(&self) -> std::sync::Arc<std::sync::atomic::AtomicU64> {
        self.epoch.clone()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn is_panel_open(&self) -> bool {
        self.panel_open
    }

    pub fn capabilities(&self) -> Capabilities {
        self.backend.lock().unwrap().capabilities()
    }

    /// Resumos para o painel: nunca o conteúdo integral dos itens. Erro de
    /// armazenamento fica registrado na classe de erro em vez de virar lista
    /// vazia silenciosa.
    pub fn summaries(&mut self) -> Vec<ItemSummary> {
        match self.repo.list() {
            Ok(items) => items,
            Err(err) => {
                let class = storage_error_class(&err);
                self.last_error_class = Some(class);
                Vec::new()
            }
        }
    }

    pub fn toggle(&mut self) -> EngineResponse {
        self.panel_open = !self.panel_open;
        EngineResponse::State {
            open: self.panel_open,
        }
    }

    pub fn close_panel(&mut self) {
        self.panel_open = false;
    }

    /// Pausar ou retomar invalida a geração: leituras em voo e a seleção já
    /// presente na área de transferência não são importadas.
    pub fn set_paused(&mut self, paused: bool) -> EngineResponse {
        if self.paused == paused {
            return EngineResponse::State {
                open: self.panel_open,
            };
        }
        self.paused = paused;
        self.generation += 1;
        self.epoch
            .store(self.generation, std::sync::atomic::Ordering::SeqCst);
        self.verified_target = None;
        write_pause_marker(&self.repo, paused);
        EngineResponse::State {
            open: self.panel_open,
        }
    }

    pub fn set_verified_target(&mut self, target: Option<VerifiedTarget>) {
        self.backend
            .lock()
            .unwrap()
            .set_verified_target(target.clone());
        self.verified_target = target;
    }

    pub fn focus_changed(&mut self) {
        self.set_verified_target(None);
    }

    /// Processa o resultado de uma leitura, aplicando política, filtro de eco e
    /// gravação serializada.
    pub fn handle_capture(
        &mut self,
        offer: OfferId,
        payload: ClipboardPayload,
        source_app_id: Option<&str>,
        generation: u64,
    ) -> EngineResponse {
        if self.paused || generation != self.generation {
            return EngineResponse::Ignored;
        }
        if self.own_offers.remove(&offer) {
            return EngineResponse::Ignored;
        }
        if !should_capture(source_app_id, &self.config.privacy) {
            // O descarte por política é explicado no status: com filtros ativos,
            // origem desconhecida pode bloquear toda a captura (RFC §08).
            self.last_error_class = Some(match source_app_id {
                Some(_) => "FilteredSource".into(),
                None => "FilteredUnknownSource".into(),
            });
            return EngineResponse::Ignored;
        }
        match self
            .repo
            .insert_or_touch(&payload, &self.config.history, now_ms())
        {
            Ok(item) => {
                self.last_error_class = None;
                EngineResponse::Captured {
                    id: item.id,
                    summaries: self.repo.list().unwrap_or_default(),
                }
            }
            Err(err) => {
                self.last_error_class = Some(storage_error_class(&err));
                EngineResponse::Error(err.to_string())
            }
        }
    }

    /// Publica a oferta, atualiza a recência uma vez e, no modo automático com
    /// destino verificado, envia exatamente uma combinação de teclas.
    pub fn activate(&mut self, id: ItemId, generation: u64) -> EngineResponse {
        if generation != self.generation {
            return EngineResponse::Error("geração obsoleta".into());
        }
        if self.activation_pending {
            return EngineResponse::Error("ativação em andamento".into());
        }
        let Some(item) = self.repo.get(id).unwrap_or(None) else {
            return EngineResponse::Error("item ausente".into());
        };
        if !item.available {
            return EngineResponse::Error("conteúdo indisponível".into());
        }

        self.activation_pending = true;
        let result = (|| -> Result<(OfferId, bool), String> {
            let offer = self.backend.lock().unwrap().publish(&item).map_err(|err| {
                self.last_error_class = Some(format!("{err:?}"));
                err.to_string()
            })?;
            self.own_offers.insert(offer.clone());
            self.panel_open = false;
            self.repo.touch(id, now_ms()).map_err(|err| {
                self.last_error_class = Some(storage_error_class(&err));
                err.to_string()
            })?;

            let mut pasted = false;
            if self.config.paste.mode == PasteMode::Auto
                && self.backend.lock().unwrap().capabilities().paste
            {
                let valid = self
                    .verified_target
                    .as_ref()
                    .is_some_and(|t| t.is_valid_at(now_ms()));
                if let Some(target) = self.verified_target.as_ref().filter(|_| valid) {
                    let keys = if is_terminal(&target.app_id)
                        && self.config.paste.terminal_binding == "Ctrl+Shift+V"
                    {
                        Shortcut::ctrl_shift_v()
                    } else {
                        Shortcut::ctrl_v()
                    };
                    match self.backend.lock().unwrap().paste(target, keys) {
                        Ok(()) => pasted = true,
                        Err(err) => self.last_error_class = Some(format!("{err:?}")),
                    }
                } else {
                    self.last_error_class = Some("PasteDenied".into());
                }
            }
            Ok((offer, pasted))
        })();
        self.activation_pending = false;
        match result {
            Ok((offer, pasted)) => EngineResponse::Published { offer, pasted },
            Err(err) => EngineResponse::Error(err),
        }
    }

    pub fn status(&self) -> Status {
        let (pinned_count, recent_count) = self.repo.counts().unwrap_or((0, 0));
        Status {
            version: VERSION.into(),
            capabilities: self.backend.lock().unwrap().capabilities(),
            paused: self.paused,
            pinned_count,
            recent_count,
            last_error_class: self.last_error_class.clone(),
        }
    }

    /// Fixa ou desafixa um item no repositório; o painel não guarda esse estado.
    pub fn pin(&mut self, id: ItemId, pinned: bool) -> EngineResponse {
        match self
            .repo
            .set_pinned(id, pinned, &self.config.history, now_ms())
        {
            Ok(Some(_)) => {
                self.last_error_class = None;
                EngineResponse::State {
                    open: self.panel_open,
                }
            }
            Ok(None) => {
                let class = "ItemNotFound".to_string();
                self.last_error_class = Some(class.clone());
                EngineResponse::Error(class)
            }
            Err(err) => {
                let class = storage_error_class(&err);
                self.last_error_class = Some(class.clone());
                EngineResponse::Error(class)
            }
        }
    }

    /// Inverte a fixação de um item, mantendo a seleção pelo ID no painel.
    pub fn toggle_pin(&mut self, id: ItemId) -> EngineResponse {
        let current = match self.repo.get(id) {
            Ok(Some(item)) => item.is_pinned,
            Ok(None) => {
                let class = "ItemNotFound".to_string();
                self.last_error_class = Some(class.clone());
                return EngineResponse::Error(class);
            }
            Err(err) => {
                let class = storage_error_class(&err);
                self.last_error_class = Some(class.clone());
                return EngineResponse::Error(class);
            }
        };
        self.pin(id, !current)
    }

    /// Remove um item do histórico e do disco, com a fila `pending_delete`.
    pub fn remove(&mut self, id: ItemId) -> EngineResponse {
        match self.repo.delete(id) {
            Ok(true) => {
                self.last_error_class = None;
                EngineResponse::Cleared
            }
            Ok(false) => {
                let class = "ItemNotFound".to_string();
                self.last_error_class = Some(class.clone());
                EngineResponse::Error(class)
            }
            Err(err) => {
                let class = storage_error_class(&err);
                self.last_error_class = Some(class.clone());
                EngineResponse::Error(class)
            }
        }
    }

    pub fn clear(&mut self, recent_only: bool) -> EngineResponse {
        let result = if recent_only {
            self.repo.clear_recent()
        } else {
            self.repo.clear_all()
        };
        match result {
            Ok(()) => {
                self.last_error_class = None;
                EngineResponse::Cleared
            }
            Err(err) => {
                self.last_error_class = Some(storage_error_class(&err));
                EngineResponse::Error(err.to_string())
            }
        }
    }

    pub fn recover_files(&mut self) {
        if let Err(err) = self.repo.recover_pending_deletes() {
            self.last_error_class = Some(storage_error_class(&err));
        }
    }

    pub fn backend_handle(&self) -> Arc<Mutex<Box<dyn BackendSet + Send>>> {
        Arc::clone(&self.backend)
    }

    pub fn record_backend_error(&mut self, class: &str) {
        self.last_error_class = Some(class.to_string());
    }
}

/// Limite de bytes de cada prévia na lista servida ao painel.
const LIST_PREVIEW_LIMIT: usize = 160;

/// Trunca as prévias e reduz a lista até caber no orçamento de bytes, mantendo
/// os fixados antes dos recentes. A ativação sempre usa o conteúdo integral,
/// então truncar a prévia não perde informação útil.
pub fn fit_list(items: &[ItemSummary], budget: usize) -> Vec<ItemSummary> {
    let mut trimmed: Vec<ItemSummary> = items
        .iter()
        .map(|item| {
            let mut copy = item.clone();
            copy.preview = truncate_bytes(&copy.preview, LIST_PREVIEW_LIMIT);
            copy
        })
        .collect();

    while serde_json::to_string(&trimmed)
        .map(|s| s.len())
        .unwrap_or(usize::MAX)
        > budget
        && !trimmed.is_empty()
    {
        // Remove o último item; fixados vêm primeiro na ordenação do repositório.
        trimmed.pop();
    }
    trimmed
}

/// Trunca em `limit` bytes sem cortar um caractere UTF-8 no meio.
fn truncate_bytes(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = text[..end].to_string();
    out.push('…');
    out
}

/// Marcador de pausa em arquivo próprio do diretório de dados (0600), para que
/// a pausa sobreviva ao reinício sem alterar o esquema do Apêndice A.
const PAUSE_MARKER: &str = "paused";

fn pause_marker_path(repo: &Repository) -> std::path::PathBuf {
    repo.data_dir().join(PAUSE_MARKER)
}

fn read_pause_marker(repo: &Repository) -> bool {
    std::fs::read_to_string(pause_marker_path(repo))
        .map(|value| value.trim() == "1")
        .unwrap_or(false)
}

fn write_pause_marker(repo: &Repository, paused: bool) {
    let path = pause_marker_path(repo);
    let value = if paused { "1" } else { "0" };
    if std::fs::write(&path, value).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn storage_error_class(err: &StorageError) -> String {
    match err {
        StorageError::Corrupt(_) => "StorageCorrupt".into(),
        StorageError::Sqlite(_) => "StorageSqlite".into(),
        StorageError::Io(_) => "StorageIo".into(),
        StorageError::InvalidPng(_) => "InvalidPng".into(),
        StorageError::LimitExceeded(_) => "LimitExceeded".into(),
        StorageError::UnsupportedVersion(_) => "UnsupportedMigration".into(),
    }
}
