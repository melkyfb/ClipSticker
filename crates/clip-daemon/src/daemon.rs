//! Instância única, loop de eventos e servidor IPC do ClipSticker (RFC §08).

use crate::ipc::{self, IpcError, Op, Request, Response};
use crate::state::{Engine, EngineResponse, VERSION};
use clip_backends::traits::BackendSet;
use clip_core::config::{default_config, load_config, Config};
use clip_core::db::{Repository, StorageError};
use clip_core::types::{BackendError, Capabilities, ClipboardEvent, ClipboardPayload, OfferId};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("instância do ClipSticker já em execução nesta sessão")]
    AlreadyRunning,
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Ipc(#[from] IpcError),
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("canal interno encerrado")]
    ChannelClosed,
}

pub struct DaemonConfig {
    pub data_dir: PathBuf,
    pub socket_path: PathBuf,
    pub config: Config,
    pub initial_config_error: Option<String>,
    pub backend: Box<dyn BackendSet + Send>,
    /// Programa do painel iniciado quando o toggle abre (`None` desliga).
    pub panel_command: Option<(PathBuf, Vec<String>)>,
}

enum DaemonMessage {
    Capture {
        offer: OfferId,
        payload: ClipboardPayload,
        generation: u64,
    },
    BackendError(String),
    Disconnected,
}

pub struct Daemon {
    engine: Engine,
    listener: UnixListener,
    socket_path: PathBuf,
    commands: Receiver<DaemonMessage>,
    panel_command: Option<(PathBuf, Vec<String>)>,
    _worker: thread::JoinHandle<()>,
}

impl Daemon {
    pub fn new(cfg: DaemonConfig) -> Result<Self, DaemonError> {
        let repo = Repository::open(&cfg.data_dir)?;
        let mut engine = match cfg.initial_config_error {
            Some(err) => Engine::new_paused(repo, cfg.config, cfg.backend, err),
            None => Engine::new(repo, cfg.config, cfg.backend),
        };
        engine.recover_files();

        ipc::ensure_runtime_dir(&cfg.socket_path)?;
        if cfg.socket_path.exists() {
            if UnixStream::connect(&cfg.socket_path).is_ok() {
                return Err(DaemonError::AlreadyRunning);
            }
            let _ = std::fs::remove_file(&cfg.socket_path);
        }
        let listener = UnixListener::bind(&cfg.socket_path)?;
        let _ = std::fs::set_permissions(&cfg.socket_path, std::fs::Permissions::from_mode(0o600));
        listener.set_nonblocking(true)?;

        let (events_tx, events_rx) = mpsc::channel();
        let (cmd_tx, commands) = mpsc::channel();
        let handle = engine.backend_handle();
        handle.lock().unwrap().watch(events_tx)?;

        let worker = thread::spawn(move || {
            while let Ok(event) = events_rx.recv() {
                match event {
                    ClipboardEvent::Offer { generation, .. } => {
                        match handle.lock().unwrap().read_current(generation) {
                            Ok((offer, payload)) => {
                                let _ = cmd_tx.send(DaemonMessage::Capture {
                                    offer,
                                    payload,
                                    generation,
                                });
                            }
                            Err(err) => {
                                let _ =
                                    cmd_tx.send(DaemonMessage::BackendError(format!("{err:?}")));
                            }
                        }
                    }
                    ClipboardEvent::Empty { .. } => {}
                    ClipboardEvent::Disconnected { .. } => {
                        let _ = cmd_tx.send(DaemonMessage::Disconnected);
                    }
                }
            }
        });

        Ok(Self {
            engine,
            listener,
            socket_path: cfg.socket_path,
            commands,
            panel_command: cfg.panel_command,
            _worker: worker,
        })
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Processa um pedido sem o loop de eventos; usado por testes e pela CLI.
    pub fn request(&mut self, req: Request) -> Response {
        handle_request(&mut self.engine, req, self.panel_command.as_ref())
    }

    pub fn run(&mut self) -> Result<(), DaemonError> {
        let Self {
            engine,
            listener,
            commands,
            panel_command,
            ..
        } = self;
        let uid = ipc::current_uid();
        loop {
            match commands.recv_timeout(Duration::from_millis(20)) {
                Ok(msg) => handle_message(engine, msg),
                Err(RecvTimeoutError::Timeout) => {
                    match ipc::serve_once(listener, uid, |req| {
                        handle_request(engine, req, panel_command.as_ref())
                    }) {
                        Ok(()) => {}
                        Err(IpcError::Io(err))
                            if matches!(
                                err.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(err) => eprintln!("clipsticker ipc: {err}"),
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Err(DaemonError::ChannelClosed),
            }
        }
    }
}

fn handle_message(engine: &mut Engine, msg: DaemonMessage) {
    match msg {
        DaemonMessage::Capture {
            offer,
            payload,
            generation,
        } => {
            let _ = engine.handle_capture(offer, payload, None, generation);
        }
        DaemonMessage::BackendError(class) => engine.record_backend_error(&class),
        DaemonMessage::Disconnected => engine.record_backend_error("ConnectionLost"),
    }
}

/// Inicia o painel como processo separado quando o toggle abre (RFC §03).
fn spawn_panel(panel: Option<&(PathBuf, Vec<String>)>) {
    let Some((program, args)) = panel else {
        return;
    };
    match std::process::Command::new(program).args(args).spawn() {
        Ok(_child) => {}
        Err(err) => eprintln!("clipsticker: painel não iniciado ({err})"),
    }
}

fn handle_request(
    engine: &mut Engine,
    req: Request,
    panel: Option<&(PathBuf, Vec<String>)>,
) -> Response {
    let base = |ok: bool,
                state: Option<String>,
                status: Option<clip_core::types::Status>,
                items: Option<Vec<clip_core::types::ItemSummary>>,
                error: Option<String>| Response {
        v: 1,
        id: req.id,
        ok,
        state,
        status,
        items,
        error,
    };
    match req.op {
        Op::Toggle => match engine.toggle() {
            EngineResponse::State { open } => {
                if open {
                    spawn_panel(panel);
                }
                base(
                    true,
                    Some(if open { "open" } else { "closed" }.into()),
                    None,
                    None,
                    None,
                )
            }
            EngineResponse::Error(err) => base(false, None, None, None, Some(err)),
            _ => base(false, None, None, None, Some("resposta inesperada".into())),
        },
        Op::Status => base(true, None, Some(engine.status()), None, None),
        Op::Pause => {
            engine.set_paused(true);
            base(true, Some("paused".into()), None, None, None)
        }
        Op::Resume => {
            engine.set_paused(false);
            base(true, Some("resumed".into()), None, None, None)
        }
        Op::Clear => match engine.clear(true) {
            EngineResponse::Cleared => base(true, Some("cleared".into()), None, None, None),
            EngineResponse::Error(err) => base(false, None, None, None, Some(err)),
            _ => base(false, None, None, None, Some("resposta inesperada".into())),
        },
        Op::ClearAll => match engine.clear(false) {
            EngineResponse::Cleared => base(true, Some("cleared_all".into()), None, None, None),
            EngineResponse::Error(err) => base(false, None, None, None, Some(err)),
            _ => base(false, None, None, None, Some("resposta inesperada".into())),
        },
        // A lista traz apenas resumos limitados; o conteúdo integral fica no
        // repositório e a resposta precisa caber no limite de 4 KiB.
        Op::List => base(
            true,
            None,
            None,
            Some(crate::state::fit_list(&engine.summaries(), 3_000)),
            None,
        ),
        Op::Activate => match req.item {
            Some(id) => match engine.activate(id, engine.generation()) {
                EngineResponse::Published { .. } => {
                    base(true, Some("published".into()), None, None, None)
                }
                EngineResponse::Error(err) => base(false, None, None, None, Some(err)),
                _ => base(false, None, None, None, Some("resposta inesperada".into())),
            },
            None => base(false, None, None, None, Some("activate exige item".into())),
        },
        // Fixar e remover são mutações do repositório: o painel apenas pede.
        Op::Pin => match req.item {
            Some(id) => match engine.toggle_pin(id) {
                EngineResponse::State { .. } => base(true, Some("pinned".into()), None, None, None),
                EngineResponse::Error(err) => base(false, None, None, None, Some(err)),
                _ => base(false, None, None, None, Some("resposta inesperada".into())),
            },
            None => base(false, None, None, None, Some("pin exige item".into())),
        },
        Op::Delete => match req.item {
            Some(id) => match engine.remove(id) {
                EngineResponse::Cleared => base(true, Some("deleted".into()), None, None, None),
                EngineResponse::Error(err) => base(false, None, None, None, Some(err)),
                _ => base(false, None, None, None, Some("resposta inesperada".into())),
            },
            None => base(false, None, None, None, Some("delete exige item".into())),
        },
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

pub fn run_daemon(cfg: DaemonConfig) -> Result<(), DaemonError> {
    let mut daemon = Daemon::new(cfg)?;
    daemon.run()
}

/// Caminhos XDG e configuração da sessão gráfica atual.
pub fn run_default_daemon() -> Result<(), DaemonError> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"))
        .join("clipsticker");
    let config_path = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
        .join("clipsticker")
        .join("config.toml");

    let (config, initial_config_error) = match load_config(&config_path) {
        Ok(cfg) => (cfg, None),
        Err(err) => (default_config(), Some(err.to_string())),
    };

    // Até a integração do adaptador Wayland/COSMIC, nenhuma capacidade é
    // reivindicada: o daemon não captura, não publica e não auto-cola.
    let (backend, ctrl) = clip_backends::mock::MockBackend::new();
    ctrl.reconnect(Capabilities::default());

    eprintln!(
        "clipsticker {VERSION}: daemon iniciado com backend simulado — \
         nesta build o daemon não captura nem publica conteúdo"
    );
    run_daemon(DaemonConfig {
        data_dir,
        socket_path: ipc::socket_path(),
        config,
        initial_config_error,
        backend: Box::new(backend),
        panel_command: default_panel_command(),
    })
}

/// Comando do painel: `CLIPSTICKER_PANEL` (programa e argumentos) ou o binário
/// irmão `clipsticker-panel`.
fn default_panel_command() -> Option<(PathBuf, Vec<String>)> {
    if let Some(command) = panel_command_from_env(std::env::var_os("CLIPSTICKER_PANEL")) {
        return Some(command);
    }
    let exe = std::env::current_exe().ok()?;
    let panel = exe.with_file_name("clipsticker-panel");
    panel.exists().then_some((panel, Vec::new()))
}

/// Interpreta `CLIPSTICKER_PANEL`: a primeira palavra é o programa, o resto são
/// argumentos. Uso previsto em testes e em setups com override explícito.
pub fn panel_command_from_env(value: Option<std::ffi::OsString>) -> Option<(PathBuf, Vec<String>)> {
    use std::os::unix::ffi::OsStringExt;
    let text = std::string::String::from_utf8_lossy(&value?.into_vec()).to_string();
    let mut parts: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let program = parts.first()?.clone();
    if program.trim().is_empty() {
        return None;
    }
    Some((PathBuf::from(program), parts.split_off(1)))
}
