//! Ponte entre o daemon e o painel: pedidos sem conteúdo e mensagens de estado.

use clip_daemon::ipc::{self, IpcError, Op, Request, Response};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Mensagem de estado consumida pela superfície do painel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelMessage {
    Opened,
    Closed,
    Paused,
    Resumed,
    Cleared,
    Failed(String),
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

pub fn request(op: Op) -> Request {
    request_for(op, None)
}

pub fn request_for(op: Op, item: Option<clip_core::types::ItemId>) -> Request {
    Request {
        v: 1,
        id: next_id(),
        op,
        item,
    }
}

/// Pede os resumos ao daemon. A resposta traz apenas prévia e metadados.
pub fn list() -> Result<Vec<clip_core::types::ItemSummary>, IpcError> {
    let response = ipc::send_request(&ipc::socket_path(), &request(Op::List))?;
    Ok(response.items.unwrap_or_default())
}

/// Ativa um item pelo ID; o conteúdo integral é lido pelo daemon.
pub fn activate(item: clip_core::types::ItemId) -> Result<PanelMessage, IpcError> {
    let response = ipc::send_request(&ipc::socket_path(), &request_for(Op::Activate, Some(item)))?;
    Ok(message_from_response(response))
}

/// Converte a resposta do daemon em mensagem de painel. Respostas não trazem
/// conteúdo da área de transferência, apenas estado.
pub fn message_from_response(response: Response) -> PanelMessage {
    if !response.ok {
        return PanelMessage::Failed(
            response
                .error
                .unwrap_or_else(|| "falha desconhecida".into()),
        );
    }
    match response.state.as_deref() {
        Some("open") => PanelMessage::Opened,
        Some("closed") => PanelMessage::Closed,
        Some("paused") => PanelMessage::Paused,
        Some("resumed") => PanelMessage::Resumed,
        Some("cleared") | Some("cleared_all") => PanelMessage::Cleared,
        _ => match response.status {
            Some(_) => PanelMessage::Closed,
            None => PanelMessage::Failed("resposta sem estado".into()),
        },
    }
}

/// Envia um pedido ao daemon no socket da sessão corrente.
pub fn send(op: Op) -> Result<PanelMessage, IpcError> {
    send_to(&ipc::socket_path(), op)
}

pub fn send_to(path: &Path, op: Op) -> Result<PanelMessage, IpcError> {
    let response = ipc::send_request(path, &request(op))?;
    Ok(message_from_response(response))
}
