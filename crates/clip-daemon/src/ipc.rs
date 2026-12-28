//! Protocolo de controle JSON por linha sobre socket Unix (RFC §08).

use clip_core::types::{ItemId, Status};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub const MAX_LINE: usize = 4096;
const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error("mensagem acima de 4 KiB")]
    TooLarge,
    #[error("JSON inválido: {0}")]
    InvalidJson(String),
    #[error("versão de protocolo não suportada: {0}")]
    UnsupportedVersion(u64),
    #[error("operação desconhecida: {0}")]
    UnknownOp(String),
    #[error("usuário do par não autorizado")]
    PeerUidMismatch,
    #[error("erro de E/S: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Toggle,
    Status,
    Pause,
    Resume,
    Clear,
    ClearAll,
    /// Pede os resumos da lista; o conteúdo integral nunca trafega no protocolo.
    List,
    /// Ativa um item pelo ID, publicando-o na área de transferência.
    Activate,
    /// Fixa ou desafixa o item pelo ID.
    Pin,
    /// Remove o item pelo ID do histórico.
    Delete,
}

impl Op {
    /// Nome na linha JSON.
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::Toggle => "toggle",
            Self::Status => "status",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Clear => "clear",
            Self::ClearAll => "clear_all",
            Self::List => "list",
            Self::Activate => "activate",
            Self::Pin => "pin",
            Self::Delete => "delete",
        }
    }

    fn from_wire(s: &str) -> Option<Self> {
        match s {
            "toggle" => Some(Self::Toggle),
            "status" => Some(Self::Status),
            "pause" => Some(Self::Pause),
            "resume" => Some(Self::Resume),
            "clear" => Some(Self::Clear),
            "clear_all" => Some(Self::ClearAll),
            "list" => Some(Self::List),
            "activate" => Some(Self::Activate),
            "pin" => Some(Self::Pin),
            "delete" => Some(Self::Delete),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    pub id: u64,
    pub op: Op,
    /// ID do item para `activate`; ausente nas demais operações.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub v: u32,
    pub id: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// Resumos da lista, apenas para `list`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<clip_core::types::ItemSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn encode(req: &Request) -> String {
    serde_json::to_string(req).expect("Request always serializes")
}

pub fn encode_response(resp: &Response) -> String {
    serde_json::to_string(resp).expect("Response always serializes")
}

pub fn decode_line(line: &str) -> Result<Request, IpcError> {
    if line.len() > MAX_LINE {
        return Err(IpcError::TooLarge);
    }
    let value: serde_json::Value =
        serde_json::from_str(line).map_err(|e| IpcError::InvalidJson(e.to_string()))?;
    let table = value
        .as_object()
        .ok_or_else(|| IpcError::InvalidJson("raiz deve ser objeto".into()))?;
    for key in table.keys() {
        if !matches!(key.as_str(), "v" | "id" | "op" | "item") {
            return Err(IpcError::InvalidJson(format!("campo não permitido: {key}")));
        }
    }
    let version = table
        .get("v")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| IpcError::InvalidJson("v ausente ou inválido".into()))?;
    if version != PROTOCOL_VERSION as u64 {
        return Err(IpcError::UnsupportedVersion(version));
    }
    let id = table
        .get("id")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| IpcError::InvalidJson("id ausente ou inválido".into()))?;
    let op = table
        .get("op")
        .and_then(|v| v.as_str())
        .ok_or_else(|| IpcError::InvalidJson("op ausente ou inválido".into()))?;
    let op = Op::from_wire(op).ok_or_else(|| IpcError::UnknownOp(op.to_string()))?;
    let item = match table.get("item") {
        None => None,
        Some(value) => Some(
            value
                .as_i64()
                .ok_or_else(|| IpcError::InvalidJson("item deve ser um inteiro".into()))?,
        ),
    };
    // `activate`, `pin` e `delete` agem sobre um item; as demais não aceitam ID.
    match (op, &item) {
        (Op::Activate | Op::Pin | Op::Delete, None) => {
            return Err(IpcError::InvalidJson(format!(
                "{} exige item",
                op.as_wire()
            )))
        }
        (Op::Activate | Op::Pin | Op::Delete, Some(_)) => {}
        (_, None) => {}
        (_, Some(_)) => {
            return Err(IpcError::InvalidJson(
                "item só é aceito em activate, pin e delete".into(),
            ))
        }
    }
    Ok(Request {
        v: PROTOCOL_VERSION,
        id,
        op,
        item,
    })
}

pub fn decode_response_line(line: &str) -> Result<Response, IpcError> {
    if line.len() > MAX_LINE {
        return Err(IpcError::TooLarge);
    }
    let resp: Response =
        serde_json::from_str(line).map_err(|e| IpcError::InvalidJson(e.to_string()))?;
    if resp.v != PROTOCOL_VERSION {
        return Err(IpcError::UnsupportedVersion(resp.v as u64));
    }
    Ok(resp)
}

pub fn current_uid() -> u32 {
    unsafe { libc::getuid() }
}

pub fn socket_path() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", current_uid())));
    runtime.join("clipsticker")
}

/// Cria o diretório do socket com permissão 0700 quando ainda não existe.
pub fn ensure_runtime_dir(path: &Path) -> Result<(), IpcError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn peer_uid(stream: &UnixStream) -> Result<u32, IpcError> {
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut _ as *mut libc::c_void,
            &mut len,
        )
    };
    if rc != 0 {
        return Err(IpcError::PeerUidMismatch);
    }
    Ok(cred.uid)
}

fn read_line_bounded(stream: &UnixStream) -> Result<String, IpcError> {
    let reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    let n = reader.take((MAX_LINE + 2) as u64).read_line(&mut line)?;
    if n > MAX_LINE + 1 || !line.ends_with('\n') {
        return Err(IpcError::TooLarge);
    }
    line.pop();
    if line.ends_with('\r') {
        line.pop();
    }
    Ok(line)
}

/// Aceita uma conexão, valida o uid do par, processa um pedido e responde.
pub fn serve_once<F>(listener: &UnixListener, expected_uid: u32, handler: F) -> Result<(), IpcError>
where
    F: FnOnce(Request) -> Response,
{
    let (stream, _) = listener.accept()?;
    if peer_uid(&stream)? != expected_uid {
        return Err(IpcError::PeerUidMismatch);
    }
    let line = match read_line_bounded(&stream) {
        Ok(line) => line,
        Err(err) => {
            eprintln!("clipsticker ipc: {err}");
            return Err(err);
        }
    };
    let result = decode_line(&line);
    let response = match result {
        Ok(req) => handler(req),
        Err(err) => Response {
            v: PROTOCOL_VERSION,
            id: 0,
            ok: false,
            state: None,
            status: None,
            items: None,
            error: Some(err.to_string()),
        },
    };
    // Nunca fechar em silêncio: se a resposta não cabe no limite, o cliente
    // recebe um JSON válido explicando a falha.
    let mut encoded = encode_response(&response);
    if encoded.len() > MAX_LINE {
        encoded = encode_response(&Response {
            v: PROTOCOL_VERSION,
            id: response.id,
            ok: false,
            state: None,
            status: None,
            items: None,
            error: Some(IpcError::TooLarge.to_string()),
        });
    }
    writeln!(&stream, "{encoded}")?;
    (&stream).flush()?;
    Ok(())
}

pub fn send_request(path: &Path, req: &Request) -> Result<Response, IpcError> {
    let mut stream = UnixStream::connect(path)?;
    writeln!(stream, "{}", encode(req))?;
    stream.flush()?;
    let line = read_line_bounded(&stream)?;
    let response = decode_response_line(&line)?;
    if response.id != req.id {
        return Err(IpcError::InvalidJson("id da resposta diverge".into()));
    }
    Ok(response)
}
