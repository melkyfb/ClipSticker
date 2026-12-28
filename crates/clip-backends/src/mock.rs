//! Adaptador simulado determinístico para testes do daemon e da UI.

use crate::traits::{AnchorProvider, BackendSet, ClipboardProvider, PasteInjector};
use clip_core::types::{
    Anchor, BackendError, Capabilities, ClipboardEvent, ClipboardPayload, Item, OfferId, Shortcut,
    VerifiedTarget,
};
use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Default)]
struct Shared {
    events: Option<Sender<ClipboardEvent>>,
    generation: u64,
    offer_seq: u64,
    active_offer: Option<OfferId>,
    publications: Vec<OfferId>,
    sent_keys: Vec<Shortcut>,
    verified_target: Option<VerifiedTarget>,
    error: Option<BackendError>,
    capabilities: Capabilities,
    anchor: Option<Anchor>,
    offers: HashMap<OfferId, ClipboardPayload>,
    generation_offers: HashMap<u64, OfferId>,
    publish_gate: Option<(Sender<()>, mpsc::Receiver<()>)>,
}

/// Alça de controle do teste: injeta eventos, falhas e mudanças de sessão.
#[derive(Clone, Default)]
pub struct MockController {
    shared: Arc<Mutex<Shared>>,
}

/// Backend sem toolkit nem sistema de janelas, com comportamento reproduzível.
#[derive(Clone, Default)]
pub struct MockBackend {
    shared: Arc<Mutex<Shared>>,
}

impl MockBackend {
    pub fn new() -> (Self, MockController) {
        let shared = Arc::new(Mutex::new(Shared {
            capabilities: Capabilities {
                background_read: true,
                publish: true,
                layer_shell: true,
                anchor: true,
                paste: true,
                global_pointer: true,
            },
            ..Shared::default()
        }));
        (
            Self {
                shared: Arc::clone(&shared),
            },
            MockController { shared },
        )
    }

    fn check_error(shared: &Shared) -> Result<(), BackendError> {
        match &shared.error {
            Some(err) => Err(err.clone()),
            None => Ok(()),
        }
    }
}

impl MockController {
    pub fn emit_offer(&self, mime_types: Vec<String>, generation: u64) {
        let mut shared = self.shared.lock().unwrap();
        shared.generation = generation;
        if let Some(tx) = &shared.events {
            let _ = tx.send(ClipboardEvent::Offer {
                mime_types,
                generation,
            });
        }
    }

    /// Registra uma oferta com conteúdo e anuncia o evento correspondente.
    pub fn emit_offer_with_payload(&self, payload: ClipboardPayload, generation: u64) -> OfferId {
        let mut shared = self.shared.lock().unwrap();
        shared.generation = generation;
        shared.offer_seq += 1;
        let offer = OfferId(format!("mock-offer-{}", shared.offer_seq));
        shared.offers.insert(offer.clone(), payload);
        shared.generation_offers.insert(generation, offer.clone());
        let mime_types = match shared.offers.get(&offer).unwrap() {
            ClipboardPayload::Text(_) => vec!["text/plain;charset=utf-8".into()],
            ClipboardPayload::Image { .. } => vec!["image/png".into()],
        };
        if let Some(tx) = &shared.events {
            let _ = tx.send(ClipboardEvent::Offer {
                mime_types,
                generation,
            });
        }
        offer
    }

    pub fn emit_empty(&self, generation: u64) {
        let mut shared = self.shared.lock().unwrap();
        shared.generation = generation;
        if let Some(tx) = &shared.events {
            let _ = tx.send(ClipboardEvent::Empty { generation });
        }
    }

    pub fn emit_disconnected(&self, reason: &str) {
        let mut shared = self.shared.lock().unwrap();
        shared.active_offer = None;
        shared.verified_target = None;
        shared.capabilities = Capabilities::default();
        shared.error = Some(BackendError::ConnectionLost);
        if let Some(tx) = &shared.events {
            let _ = tx.send(ClipboardEvent::Disconnected {
                reason: reason.to_string(),
            });
        }
    }

    /// Troca de foco invalida o destino verificado anterior.
    pub fn focus_changed(&self) {
        self.shared.lock().unwrap().verified_target = None;
    }

    pub fn set_verified_target(&self, target: VerifiedTarget) {
        self.shared.lock().unwrap().verified_target = Some(target);
    }

    pub fn verified_target(&self) -> Option<VerifiedTarget> {
        self.shared.lock().unwrap().verified_target.clone()
    }

    pub fn set_error(&self, error: Option<BackendError>) {
        self.shared.lock().unwrap().error = error;
    }

    pub fn reconnect(&self, capabilities: Capabilities) {
        let mut shared = self.shared.lock().unwrap();
        shared.error = None;
        shared.capabilities = capabilities;
    }

    pub fn set_anchor(&self, anchor: Option<Anchor>) {
        self.shared.lock().unwrap().anchor = anchor;
    }

    /// Bloqueia a próxima publicação até que o teste libere o gate.
    pub fn set_publish_gate(&self) -> (mpsc::Receiver<()>, Sender<()>) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        self.shared.lock().unwrap().publish_gate = Some((entered_tx, release_rx));
        (entered_rx, release_tx)
    }

    pub fn active_offer(&self) -> Option<OfferId> {
        self.shared.lock().unwrap().active_offer.clone()
    }

    pub fn publications(&self) -> Vec<OfferId> {
        self.shared.lock().unwrap().publications.clone()
    }

    pub fn sent_keys(&self) -> Vec<Shortcut> {
        self.shared.lock().unwrap().sent_keys.clone()
    }
}

impl ClipboardProvider for MockBackend {
    fn watch(&mut self, events: Sender<ClipboardEvent>) -> Result<(), BackendError> {
        let mut shared = self.shared.lock().unwrap();
        Self::check_error(&shared)?;
        shared.events = Some(events);
        Ok(())
    }

    fn publish(&mut self, _item: &Item) -> Result<OfferId, BackendError> {
        let gate = {
            let mut shared = self.shared.lock().unwrap();
            Self::check_error(&shared)?;
            if !shared.capabilities.publish {
                return Err(BackendError::MissingResource);
            }
            let gate = shared.publish_gate.take();
            drop(shared);
            gate
        };
        if let Some((entered, release)) = gate {
            let _ = entered.send(());
            let _ = release.recv();
        }
        let mut shared = self.shared.lock().unwrap();
        shared.offer_seq += 1;
        let offer = OfferId(format!("mock-offer-{}", shared.offer_seq));
        shared.active_offer = Some(offer.clone());
        shared.publications.push(offer.clone());
        Ok(offer)
    }

    fn read(&mut self, offer: &OfferId) -> Result<ClipboardPayload, BackendError> {
        let shared = self.shared.lock().unwrap();
        Self::check_error(&shared)?;
        if !shared.capabilities.background_read {
            return Err(BackendError::MissingResource);
        }
        shared
            .offers
            .get(offer)
            .cloned()
            .ok_or(BackendError::InvalidOffer)
    }

    fn read_current(
        &mut self,
        generation: u64,
    ) -> Result<(OfferId, ClipboardPayload), BackendError> {
        let shared = self.shared.lock().unwrap();
        Self::check_error(&shared)?;
        let offer = shared
            .generation_offers
            .get(&generation)
            .ok_or(BackendError::InvalidOffer)?;
        let payload = shared.offers.get(offer).ok_or(BackendError::InvalidOffer)?;
        Ok((offer.clone(), payload.clone()))
    }
}

impl AnchorProvider for MockBackend {
    fn locate(&self) -> Result<Option<Anchor>, BackendError> {
        let shared = self.shared.lock().unwrap();
        Self::check_error(&shared)?;
        if !shared.capabilities.anchor {
            return Err(BackendError::MissingResource);
        }
        Ok(shared.anchor.clone())
    }
}

impl PasteInjector for MockBackend {
    fn paste(&mut self, target: &VerifiedTarget, keys: Shortcut) -> Result<(), BackendError> {
        let mut shared = self.shared.lock().unwrap();
        Self::check_error(&shared)?;
        if !shared.capabilities.paste {
            return Err(BackendError::PermissionDenied);
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let valid = shared
            .verified_target
            .as_ref()
            .is_some_and(|v| v == target && target.is_valid_at(now_ms));
        if !valid {
            return Err(BackendError::PermissionDenied);
        }
        shared.sent_keys.push(keys);
        Ok(())
    }

    fn set_verified_target(&mut self, target: Option<VerifiedTarget>) {
        self.shared.lock().unwrap().verified_target = target;
    }
}

impl BackendSet for MockBackend {
    fn capabilities(&self) -> Capabilities {
        self.shared.lock().unwrap().capabilities
    }
}
