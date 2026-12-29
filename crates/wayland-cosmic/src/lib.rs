//! Adaptador Wayland/COSMIC do ClipSticker (RFC §04).
//!
//! A classificação de capacidades é pura e testável: uma interface anunciada
//! pelo compositor só vira capacidade quando a sessão a autorizou. O uso real de
//! `ext-data-control-v1`/`wlr-data-control` e do layer-shell acontece na
//! superfície GTK4 (`gtk4-layer-shell`), que é quem materializa a janela.

/// Ligações geradas do protocolo `wlr-data-control-unstable-v1` (wlroots).
pub mod data_control {
    use self::__interfaces::*;
    // O código gerado referencia `super::wayland_client`, `super::wayland_backend`
    // e as interfaces do protocolo base (`wl_seat`); estes aliases resolvem.
    #[allow(unused_imports)]
    use ::wayland_backend;
    use ::wayland_client;
    pub use ::wayland_client::protocol::wl_seat;
    pub mod __interfaces {
        // O gerador referencia as constantes de interface do protocolo base.
        pub use ::wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/wlr-data-control-unstable-v1.xml");
    }
    wayland_scanner::generate_client_code!("protocol/wlr-data-control-unstable-v1.xml");
}

pub mod live;

use clip_backends::traits::{AnchorProvider, BackendSet, ClipboardProvider, PasteInjector};
use clip_core::types::{
    Anchor, BackendError, Capabilities, ClipboardEvent, ClipboardPayload, Item, OfferId, Shortcut,
    VerifiedTarget,
};
use std::sync::mpsc::Sender;

/// Interfaces que dão leitura e publicação da seleção.
const DATA_CONTROL: &[&str] = &[
    "zwp_linux_data_device_manager_v3",
    "zwlr_data_control_manager_v1",
    "ext_data_control_manager_v1",
];
/// Interfaces da superfície do painel.
const LAYER_SHELL: &[&str] = &["zwlr_layer_shell_v1", "wlr_layer_shell_v1"];
/// Injeção de entrada; o COSMIC não a expõe sem autorização explícita.
const VIRTUAL_KEYBOARD: &[&str] = &["zwp_virtual_keyboard_manager_v1"];

/// Classifica capacidades a partir das interfaces anunciadas e das autorizadas.
///
/// Anúncio sem autorização não habilita nada: o adaptador é fail-closed.
pub fn probe_capabilities<A: AsRef<str>, B: AsRef<str>>(
    interfaces: &[A],
    authorized: &[B],
) -> Capabilities {
    let has = |names: &[&str]| {
        names.iter().any(|name| {
            interfaces.iter().any(|i| i.as_ref() == *name)
                && authorized.iter().any(|a| a.as_ref() == *name)
        })
    };
    let data_control = has(DATA_CONTROL);
    Capabilities {
        background_read: data_control,
        publish: data_control,
        layer_shell: has(LAYER_SHELL),
        anchor: false,
        paste: has(VIRTUAL_KEYBOARD),
        global_pointer: false,
    }
}

/// Backend Wayland/COSMIC. Sem conexão ativa nenhuma capacidade é reivindicada.
#[derive(Debug, Default)]
pub struct CosmicBackend {
    capabilities: Capabilities,
    events: Option<Sender<ClipboardEvent>>,
    verified_target: Option<VerifiedTarget>,
}

impl CosmicBackend {
    /// Constrói o adaptador a partir do registro de interfaces da sessão.
    pub fn connect(interfaces: &[&str], authorized: &[&str]) -> Self {
        let owned: Vec<String> = interfaces.iter().map(|s| s.to_string()).collect();
        let allowed: Vec<String> = authorized.iter().map(|s| s.to_string()).collect();
        Self {
            capabilities: probe_capabilities(&owned, &allowed),
            events: None,
            verified_target: None,
        }
    }

    /// Adaptador sem conexão: nenhuma capacidade e toda operação falha.
    pub fn disconnected() -> Self {
        Self::default()
    }

    /// Reconecta reavaliando as capacidades a partir do registro atual.
    pub fn reconnect(&mut self, interfaces: &[&str], authorized: &[&str]) {
        *self = Self::connect(interfaces, authorized);
    }
}

impl ClipboardProvider for CosmicBackend {
    fn watch(&mut self, events: Sender<ClipboardEvent>) -> Result<(), BackendError> {
        if !self.capabilities.background_read {
            return Err(BackendError::MissingResource);
        }
        self.events = Some(events);
        Ok(())
    }

    fn publish(&mut self, _item: &Item) -> Result<OfferId, BackendError> {
        if !self.capabilities.publish {
            return Err(BackendError::MissingResource);
        }
        // A publicação real passa pelo data-device da sessão; sem conexão
        // estabelecida não há oferta própria a registrar.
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

impl AnchorProvider for CosmicBackend {
    fn locate(&self) -> Result<Option<Anchor>, BackendError> {
        if !self.capabilities.anchor {
            return Err(BackendError::MissingResource);
        }
        Ok(None)
    }
}

impl PasteInjector for CosmicBackend {
    fn paste(&mut self, target: &VerifiedTarget, _keys: Shortcut) -> Result<(), BackendError> {
        if !self.capabilities.paste {
            return Err(BackendError::PermissionDenied);
        }
        // Sem destino verificado vigente, nenhuma tecla é enviada (RFC §05).
        match &self.verified_target {
            Some(verified) if verified == target => Ok(()),
            _ => Err(BackendError::PermissionDenied),
        }
    }

    fn set_verified_target(&mut self, target: Option<VerifiedTarget>) {
        self.verified_target = target;
    }
}

impl BackendSet for CosmicBackend {
    fn capabilities(&self) -> Capabilities {
        self.capabilities
    }
}
