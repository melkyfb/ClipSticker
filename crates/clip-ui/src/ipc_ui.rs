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
    list_from(&ipc::socket_path())
}

/// Pede os resumos em um socket explícito; usado por quem precisa isolar o
/// ambiente (testes) do daemon da sessão.
pub fn list_from(path: &Path) -> Result<Vec<clip_core::types::ItemSummary>, IpcError> {
    let response = ipc::send_request(path, &request(Op::List))?;
    Ok(response.items.unwrap_or_default())
}

/// Ativa um item pelo ID; o conteúdo integral é lido pelo daemon.
pub fn activate(item: clip_core::types::ItemId) -> Result<PanelMessage, IpcError> {
    send_to(&ipc::socket_path(), Op::Activate, Some(item))
}

/// Fixa ou desafixa o item no repositório do daemon.
pub fn pin(item: clip_core::types::ItemId) -> Result<PanelMessage, IpcError> {
    send_to(&ipc::socket_path(), Op::Pin, Some(item))
}

/// Remove o item do histórico no daemon.
pub fn remove(item: clip_core::types::ItemId) -> Result<PanelMessage, IpcError> {
    send_to(&ipc::socket_path(), Op::Delete, Some(item))
}

fn send_to(
    path: &Path,
    op: Op,
    item: Option<clip_core::types::ItemId>,
) -> Result<PanelMessage, IpcError> {
    let response = ipc::send_request(path, &request_for(op, item))?;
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
pub fn toggle() -> Result<PanelMessage, IpcError> {
    send_to(&ipc::socket_path(), Op::Toggle, None)
}

pub fn send(path: &Path, op: Op) -> Result<PanelMessage, IpcError> {
    send_to(path, op, None)
}
