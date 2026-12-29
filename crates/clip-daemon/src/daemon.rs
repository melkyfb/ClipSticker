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
        let epoch = engine.epoch_handle();

        let worker = thread::spawn(move || {
            while let Ok(event) = events_rx.recv() {
                match event {
                    ClipboardEvent::Offer {
                        generation: backend_generation,
                        ..
                    } => {
                        // A geração do backend identifica a oferta a ler; a do
                        // daemon marca a época (pausa/retomada) em que a captura
                        // começou — leituras em voo de antes da pausa são descartadas.
                        let current_epoch = epoch.load(std::sync::atomic::Ordering::SeqCst);
                        match handle.lock().unwrap().read_current(backend_generation) {
                            Ok((offer, payload)) => {
                                let _ = cmd_tx.send(DaemonMessage::Capture {
                                    offer,
                                    payload,
                                    generation: current_epoch,
                                });
                            }
                            // A oferta foi substituída por uma seleção mais nova
                            // antes da leitura: a próxima geração cobre o conteúdo.
                            Err(BackendError::InvalidOffer | BackendError::MissingResource) => {}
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

    // Com sessão Wayland e data-control disponível, usa o adaptador vivo; sem
    // eles, cai no simulado e declara que não captura.
    let (backend, note) = match live_backend() {
        Some((backend, capabilities)) => (
            backend,
            format!(
                "backend Wayland vivo (leitura={} publicação={})",
                capabilities.background_read, capabilities.publish
            ),
        ),
        None => {
            let (backend, ctrl) = clip_backends::mock::MockBackend::new();
            ctrl.reconnect(Capabilities::default());
            (
                Box::new(backend) as Box<dyn BackendSet + Send>,
                "backend simulado — o daemon não captura nem publica conteúdo".to_string(),
            )
        }
    };

    eprintln!("clipsticker {VERSION}: daemon iniciado com {note}");
    run_daemon(DaemonConfig {
        data_dir,
        socket_path: ipc::socket_path(),
        config,
        initial_config_error,
        backend,
        panel_command: default_panel_command(),
    })
}

/// Backend vivo quando existe sessão Wayland com `wlr-data-control`.
///
/// Sem sessão ou sem a capacidade de leitura, o daemon cai no adaptador
/// simulado e declara isso no arranque.
fn live_backend() -> Option<(Box<dyn BackendSet + Send>, Capabilities)> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    let connection = wayland_cosmic::live::LiveConnection::connect().ok()?;
    let capabilities = connection.capabilities();
    if !capabilities.background_read {
        return None;
    }
    Some((
        Box::new(connection) as Box<dyn BackendSet + Send>,
        capabilities,
    ))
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

#[cfg(test)]
mod tests {
    use super::*;
    use clip_backends::mock::MockBackend;
    use clip_core::config::Config;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "clipsticker-daemon-{label}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn worker_usa_geracao_do_backend_na_leitura_e_epoca_do_motor_na_captura() {
        let dir = temp_dir("epoch-capture");
        let (backend, ctrl) = MockBackend::new();
        let daemon_dir = dir.join("data");
        std::fs::create_dir_all(&daemon_dir).unwrap();
        let mut daemon = Daemon::new(DaemonConfig {
            data_dir: daemon_dir,
            socket_path: dir.join("runtime").join("clipsticker"),
            config: Config::default(),
            initial_config_error: None,
            backend: Box::new(backend),
            panel_command: None,
        })
        .unwrap();

        // A geração interna do backend (77) não coincide com a época do motor (1).
        // Se o worker passasse a geração do backend ao ler, não encontraria a oferta.
        let offer = ctrl.emit_offer_with_payload(
            ClipboardPayload::Text("capturado-pelo-worker".to_string()),
            77,
        );
        let msg = daemon
            .commands
            .recv_timeout(Duration::from_secs(2))
            .expect("worker deve entregar captura");
        let DaemonMessage::Capture {
            offer: got_offer,
            generation,
            payload,
        } = msg
        else {
            panic!("esperava mensagem de captura");
        };
        assert_eq!(got_offer, offer);
        assert_eq!(generation, daemon.engine.generation());
        handle_message(
            &mut daemon.engine,
            DaemonMessage::Capture {
                offer: got_offer,
                generation,
                payload,
            },
        );
        assert_eq!(daemon.engine.summaries().len(), 1);

        // Após pausar/retomar, capturas que saíram na época antiga são descartadas.
        daemon.engine.set_paused(true);
        daemon.engine.set_paused(false);
        handle_message(
            &mut daemon.engine,
            DaemonMessage::Capture {
                offer,
                payload: ClipboardPayload::Text("velho-em-voo".to_string()),
                generation,
            },
        );
        assert_eq!(daemon.engine.summaries().len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
