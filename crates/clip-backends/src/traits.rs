//! Contratos de plataforma do RFC §04.

use clip_core::types::{
    Anchor, BackendError, Capabilities, ClipboardEvent, ClipboardPayload, Item, OfferId, Shortcut,
    VerifiedTarget,
};
use std::sync::mpsc::Sender;

pub trait ClipboardProvider {
    /// Registra o canal de eventos e inicia a observação da seleção.
    fn watch(&mut self, events: Sender<ClipboardEvent>) -> Result<(), BackendError>;
    /// Publica um item na seleção do sistema e devolve o identificador do eco próprio.
    fn publish(&mut self, item: &Item) -> Result<OfferId, BackendError>;
    /// Lê o conteúdo de uma oferta anunciada, aplicando limites durante a leitura.
    fn read(&mut self, offer: &OfferId) -> Result<ClipboardPayload, BackendError>;
    /// Lê a oferta vigente de uma geração, devolvendo sua identidade e conteúdo.
    fn read_current(
        &mut self,
        generation: u64,
    ) -> Result<(OfferId, ClipboardPayload), BackendError>;
}

pub trait AnchorProvider {
    /// Retorna o retângulo da âncora de texto, se disponível.
    fn locate(&self) -> Result<Option<Anchor>, BackendError>;
}

pub trait PasteInjector {
    /// Injeta `keys` apenas se `target` for o destino verificado e ainda válido.
    fn paste(&mut self, target: &VerifiedTarget, keys: Shortcut) -> Result<(), BackendError>;
    /// Atualiza o destino verificado; troca de foco deve passar `None`.
    fn set_verified_target(&mut self, _target: Option<VerifiedTarget>) {}
}

/// Conjunto mínimo de capacidades exigido pelo daemon.
pub trait BackendSet: ClipboardProvider + AnchorProvider + PasteInjector {
    fn capabilities(&self) -> Capabilities;
}
