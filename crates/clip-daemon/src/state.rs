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
    panel_open: bool,
    own_offers: HashSet<OfferId>,
    activation_pending: bool,
    verified_target: Option<VerifiedTarget>,
    last_error_class: Option<String>,
}

impl Engine {
    pub fn new(repo: Repository, config: Config, backend: Box<dyn BackendSet + Send>) -> Self {
        Self {
            repo,
            config,
            backend: Arc::new(Mutex::new(backend)),
            paused: false,
            generation: 1,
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

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn is_panel_open(&self) -> bool {
        self.panel_open
    }

    pub fn capabilities(&self) -> Capabilities {
        self.backend.lock().unwrap().capabilities()
    }

    /// Resumos para o painel: nunca o conteúdo integral dos itens.
    pub fn summaries(&self) -> Vec<ItemSummary> {
        self.repo.list().unwrap_or_default()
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
        self.verified_target = None;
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
