//! Backend X11: capacidades por extensão e operações da seleção.

use clip_backends::traits::{AnchorProvider, BackendSet, ClipboardProvider, PasteInjector};
use clip_core::types::{
    Anchor, BackendError, Capabilities, ClipboardEvent, ClipboardPayload, Item, OfferId, Shortcut,
    VerifiedTarget,
};
use std::sync::mpsc::Sender;

/// XQueryPointer: posição global do ponteiro para a âncora.
const QUERY_POINTER: &str = "XQueryPointer";
/// XFixes: região de entrada e mudança de foco.
const FIXES: &str = "XFixes";
/// XTest: injeção de teclas no destino verificado.
const TEST: &str = "XTEST";

/// Classifica capacidades a partir das extensões presentes no display.
pub fn probe_capabilities<A: AsRef<str>>(extensions: &[A]) -> Capabilities {
    let has = |name: &str| extensions.iter().any(|e| e.as_ref() == name);
    Capabilities {
        background_read: false,
        publish: false,
        layer_shell: false,
        anchor: has(FIXES),
        paste: has(TEST),
        global_pointer: has(QUERY_POINTER),
    }
}

/// Backend X11. Sem conexão ativa nenhuma capacidade é reivindicada.
#[derive(Debug, Default)]
pub struct X11Backend {
    capabilities: Capabilities,
    events: Option<Sender<ClipboardEvent>>,
    verified_target: Option<VerifiedTarget>,
}

impl X11Backend {
    /// Constrói o adaptador a partir das extensões do display.
    pub fn connect(extensions: &[&str]) -> Self {
        let owned: Vec<String> = extensions.iter().map(|s| s.to_string()).collect();
        Self {
            capabilities: probe_capabilities(&owned),
            events: None,
            verified_target: None,
        }
    }

    /// Adaptador sem display: nenhuma capacidade e toda operação falha.
    pub fn disconnected() -> Self {
        Self::default()
    }

    /// Reconecta reavaliando as extensões do display.
    pub fn reconnect(&mut self, extensions: &[&str]) {
        *self = Self::connect(extensions);
    }
}

impl ClipboardProvider for X11Backend {
    fn watch(&mut self, events: Sender<ClipboardEvent>) -> Result<(), BackendError> {
        if self.events.is_none() && self.capabilities == Capabilities::default() {
            return Err(BackendError::MissingResource);
        }
        self.events = Some(events);
        Ok(())
    }

    fn publish(&mut self, _item: &Item) -> Result<OfferId, BackendError> {
        if !self.capabilities.publish {
            return Err(BackendError::MissingResource);
        }
        Err(BackendError::ConnectionLost)
    }

    fn read(&mut self, _offer: &OfferId) -> Result<ClipboardPayload, BackendError> {
        if !self.capabilities.background_read {
            return Err(BackendError::MissingResource);
        }
        Err(BackendError::ConnectionLost)
    }

    fn read_current(
        &mut self,
        _generation: u64,
    ) -> Result<(OfferId, ClipboardPayload), BackendError> {
        if !self.capabilities.background_read {
            return Err(BackendError::MissingResource);
        }
        Err(BackendError::ConnectionLost)
    }
}

impl AnchorProvider for X11Backend {
    fn locate(&self) -> Result<Option<Anchor>, BackendError> {
        if !self.capabilities.anchor && !self.capabilities.global_pointer {
            return Err(BackendError::MissingResource);
        }
        Ok(None)
    }
}

impl PasteInjector for X11Backend {
    fn paste(&mut self, target: &VerifiedTarget, _keys: Shortcut) -> Result<(), BackendError> {
        if !self.capabilities.paste {
            return Err(BackendError::PermissionDenied);
        }
        match &self.verified_target {
            Some(verified) if verified == target => Ok(()),
            _ => Err(BackendError::PermissionDenied),
        }
    }

    fn set_verified_target(&mut self, target: Option<VerifiedTarget>) {
        self.verified_target = target;
    }
}

impl BackendSet for X11Backend {
    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }
}
