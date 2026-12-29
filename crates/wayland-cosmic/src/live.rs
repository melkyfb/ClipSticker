//! Ligação viva com o compositor via `wlr-data-control-unstable-v1`.
//!
//! Semântica do protocolo (diferente do `ext-data-control`):
//! - Ler: o compositor envia `data_offer` (que cria a oferta), depois os eventos
//!   `offer` com cada MIME type e, por fim, `selection` com a oferta vigente.
//!   Ler pede `receive(mime, fd)` e lê o pipe até o EOF escrito pela origem.
//! - Publicar: cria-se uma `source`, anuncia-se `offer(mime)` e define-se
//!   `set_selection`; o compositor entrega um fd no evento `send` para escrever.
//!
//! A thread de trabalho possui a `Connection` e o `EventQueue`; o daemon conversa
//! com ela apenas por canais.

use crate::data_control::{
    zwlr_data_control_device_v1::Event as DeviceEvents,
    zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::Event as OfferEvents,
    zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1::Event as SourceEvents,
    zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
};
use clip_backends::traits::{AnchorProvider, BackendSet, ClipboardProvider, PasteInjector};
use clip_core::types::{
    Anchor, BackendError, Capabilities, ClipboardEvent, ClipboardPayload, ContentType, Item,
    OfferId, Shortcut, VerifiedTarget,
};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wayland_client::{
    protocol::wl_registry, protocol::wl_seat, Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};

const MIME_TEXT: &str = "text/plain";
const MIME_TEXT_UTF8: &str = "text/plain;charset=utf-8";
const MANAGER: &str = "zwlr_data_control_manager_v1";
const SEAT: &str = "wl_seat";
/// Teto defensivo de leitura (16 MiB) para não esgotar memória em ofertas enormes.
const MAX_READ_BYTES: u64 = 16 * 1024 * 1024;
/// Tempo máximo esperando a origem escrever e fechar o pipe.
const READ_DEADLINE: Duration = Duration::from_secs(3);

enum Command {
    /// Entrega ao worker o canal de eventos do daemon.
    Watch(Sender<ClipboardEvent>),
    ReadCurrent {
        generation: u64,
        reply: Sender<Result<ClipboardPayload, BackendError>>,
    },
    Publish {
        item: Item,
        reply: Sender<Result<OfferId, BackendError>>,
    },
    Shutdown,
}

struct Session {
    manager: Option<ZwlrDataControlManagerV1>,
    /// Seat anunciada, ligada quando o manager existir (a ordem das globais não
    /// é garantida pelo compositor).
    seat: Option<(u32, u32)>,
    device: Option<ZwlrDataControlDeviceV1>,
    /// Canal de eventos entregue pelo `watch()` do trait.
    events: Option<Sender<ClipboardEvent>>,
    generation: u64,
    /// MIME types anunciados por oferta antes do evento `selection`.
    mimes: HashMap<String, Vec<String>>,
    /// Oferta de seleção vigente: (geração, proxy, mimes). A especificação exige
    /// destruir a oferta anterior quando chega uma nova seleção.
    current_offer: Option<(u64, ZwlrDataControlOfferV1, Vec<String>)>,
    /// Seleção primária vigente: não observamos seu conteúdo, mas precisamos
    /// destruir a oferta anterior a cada `primary_selection` (RFC do protocolo).
    current_primary: Option<ZwlrDataControlOfferV1>,
    /// Texto publicado por nós, escrito quando o compositor pedir `send`.
    own_text: Option<String>,
    own_source: Option<ZwlrDataControlSourceV1>,
    /// Esperando o `selection` resultante do nosso `set_selection` (eco próprio).
    awaiting_own_selection: bool,
    source_seq: u64,
    done: bool,
}

impl Session {
    fn new() -> Self {
        Self {
            manager: None,
            seat: None,
            device: None,
            events: None,
            generation: 0,
            mimes: HashMap::new(),
            current_offer: None,
            current_primary: None,
            own_text: None,
            own_source: None,
            awaiting_own_selection: false,
            source_seq: 0,
            done: false,
        }
    }

    /// Pede a transferência da oferta vigente para um pipe nosso.
    ///
    /// Devolve as duas pontas: a de escrita precisa continuar viva até o flush
    /// enviar o descritor ao compositor.
    fn request_read(&mut self, generation: u64) -> Result<(OwnedFd, OwnedFd), BackendError> {
        let Some((current_gen, offer, mimes)) = self.current_offer.as_ref() else {
            return Err(BackendError::InvalidOffer);
        };
        if *current_gen != generation {
            return Err(BackendError::InvalidOffer);
        }
        // Pede o que a oferta realmente anuncia, com preferência pelo texto.
        let mime = pick_text_mime(mimes).ok_or(BackendError::InvalidOffer)?;
        let (read_fd, write_fd) = pipe()?;
        offer.receive(mime.to_string(), write_fd.as_fd());
        Ok((read_fd, write_fd))
    }

    /// Publica o item como nova seleção do compositor.
    fn publish(
        &mut self,
        item: &Item,
        qh: &QueueHandle<Self>,
        connection: &Connection,
    ) -> Result<OfferId, BackendError> {
        let manager = self.manager.clone().ok_or(BackendError::MissingResource)?;
        let device = self.device.clone().ok_or(BackendError::MissingResource)?;
        match item.content_type {
            ContentType::Text => {
                let text = item
                    .text_content
                    .clone()
                    .ok_or(BackendError::MissingResource)?;
                self.own_text = Some(text);
            }
            ContentType::Image => {
                // `image_path` é relativo ao diretório de dados, que o backend
                // não conhece; publicação de imagem fica para a próxima etapa.
                return Err(BackendError::MissingResource);
            }
        }
        let source = manager.create_data_source(qh, ());
        source.offer(MIME_TEXT_UTF8.to_string());
        source.offer(MIME_TEXT.to_string());
        if let Some(old) = self.own_source.take() {
            old.destroy();
        }
        self.own_source = Some(source.clone());
        self.awaiting_own_selection = true;
        device.set_selection(Some(&source));
        let _ = connection.flush();
        self.source_seq += 1;
        Ok(OfferId(format!("wlr-source-{}", self.source_seq)))
    }
}

/// Conexão viva com a seleção do compositor da sessão.
pub struct LiveConnection {
    commands: Sender<Command>,
    worker: Option<JoinHandle<()>>,
}

impl LiveConnection {
    /// Conecta ao compositor da sessão corrente. Falha se não houver sessão
    /// Wayland, seat ou `zwlr_data_control_manager_v1`.
    pub fn connect() -> Result<Self, BackendError> {
        let (tx, commands) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || run(commands, ready_tx));
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                commands: tx,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(BackendError::ConnectionLost)
            }
        }
    }

    /// Encerra a thread de trabalho.
    pub fn shutdown(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for LiveConnection {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(commands: Receiver<Command>, ready: SyncSender<Result<(), BackendError>>) {
    let Ok(connection) = Connection::connect_to_env() else {
        let _ = ready.send(Err(BackendError::ConnectionLost));
        return;
    };
    let mut queue = connection.new_event_queue();
    let qh = queue.handle();
    let mut session = Session::new();
    connection.display().get_registry(&qh, ());

    // Handshake síncrono: `get_data_device` precisa existir antes de observar.
    for _ in 0..4 {
        let _ = queue.roundtrip(&mut session);
        if session.device.is_some() || session.done {
            break;
        }
    }
    if session.device.is_none() || session.done {
        let _ = ready.send(Err(BackendError::MissingResource));
        return;
    }
    let _ = connection.flush();
    if ready.send(Ok(())).is_err() {
        return;
    }

    'outer: loop {
        // Comandos primeiro: `watch()` precisa estar registrado antes de
        // despachar a seleção inicial que o compositor envia ao ligar o device.
        loop {
            match commands.try_recv() {
                Ok(command) => {
                    if !handle_command(command, &mut session, &qh, &connection, &mut queue) {
                        break 'outer;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break 'outer,
            }
        }

        if !dispatch_once(
            &mut queue,
            &mut session,
            &connection,
            Duration::from_millis(25),
        ) {
            break;
        }
        if session.done {
            if let Some(events) = &session.events {
                let _ = events.send(ClipboardEvent::Disconnected {
                    reason: "conexão Wayland encerrada".to_string(),
                });
            }
            break;
        }
    }
}

/// Executa um comando; devolve `false` quando o worker deve terminar.
fn handle_command(
    command: Command,
    session: &mut Session,
    qh: &QueueHandle<Session>,
    connection: &Connection,
    queue: &mut EventQueue<Session>,
) -> bool {
    match command {
        Command::Shutdown => return false,
        Command::Watch(events) => {
            session.events = Some(events);
        }
        Command::ReadCurrent { generation, reply } => {
            match session.request_read(generation) {
                Ok((read_fd, write_fd)) => {
                    // O fd só chega ao compositor no flush; sem bloquear.
                    let _ = queue.dispatch_pending(session);
                    let _ = connection.flush();
                    drop(write_fd);
                    // A leitura espera a origem; fora da thread de eventos.
                    thread::spawn(move || {
                        let result = read_pipe(read_fd, READ_DEADLINE)
                            .map(|bytes| {
                                ClipboardPayload::Text(String::from_utf8_lossy(&bytes).into_owned())
                            })
                            .map_err(|_| BackendError::Timeout);
                        let _ = reply.send(result);
                    });
                }
                Err(err) => {
                    let _ = reply.send(Err(err));
                }
            }
        }
        Command::Publish { item, reply } => {
            let _ = reply.send(session.publish(&item, qh, connection));
        }
    }
    let _ = queue.dispatch_pending(session);
    let _ = connection.flush();
    true
}

/// Lê e despacha eventos do socket com espera limitada, sem monopolizar a thread.
/// Devolve `false` se a conexão com o compositor caiu.
fn dispatch_once(
    queue: &mut EventQueue<Session>,
    session: &mut Session,
    connection: &Connection,
    timeout: Duration,
) -> bool {
    if queue.dispatch_pending(session).is_err() {
        return false;
    }
    if connection.flush().is_err() {
        return false;
    }
    if let Some(guard) = connection.prepare_read() {
        let mut pfd = libc::pollfd {
            fd: guard.connection_fd().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = timeout.as_millis().clamp(1, 1000) as libc::c_int;
        let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
        if rc < 0 {
            // EINTR é normal; outros erros indicam descritor inválido.
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return false;
            }
        } else if rc > 0
            && (pfd.revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0
            && guard.read().is_err()
        {
            return false;
        }
    }
    if queue.dispatch_pending(session).is_err() {
        return false;
    }
    connection.flush().is_ok()
}

impl ClipboardProvider for LiveConnection {
    fn watch(&mut self, events: Sender<ClipboardEvent>) -> Result<(), BackendError> {
        self.commands
            .send(Command::Watch(events))
            .map_err(|_| BackendError::ConnectionLost)
    }

    fn publish(&mut self, item: &Item) -> Result<OfferId, BackendError> {
        let (tx, rx) = mpsc::channel();
        self.commands
            .send(Command::Publish {
                item: item.clone(),
                reply: tx,
            })
            .map_err(|_| BackendError::ConnectionLost)?;
        rx.recv_timeout(READ_DEADLINE)
            .map_err(|_| BackendError::Timeout)?
    }

    fn read(&mut self, offer: &OfferId) -> Result<ClipboardPayload, BackendError> {
        let generation: u64 = offer
            .0
            .strip_prefix("wlr-offer-")
            .and_then(|s| s.parse().ok())
            .ok_or(BackendError::InvalidOffer)?;
        self.read_current(generation).map(|(_, payload)| payload)
    }

    fn read_current(
        &mut self,
        generation: u64,
    ) -> Result<(OfferId, ClipboardPayload), BackendError> {
        let (tx, rx) = mpsc::channel();
        self.commands
            .send(Command::ReadCurrent {
                generation,
                reply: tx,
            })
            .map_err(|_| BackendError::ConnectionLost)?;
        let payload = rx
            .recv_timeout(READ_DEADLINE + Duration::from_secs(1))
            .map_err(|err| match err {
                RecvTimeoutError::Timeout => BackendError::Timeout,
                RecvTimeoutError::Disconnected => BackendError::ConnectionLost,
            })??;
        Ok((OfferId(format!("wlr-offer-{generation}")), payload))
    }
}

impl AnchorProvider for LiveConnection {
    /// A âncora por caret depende de AT-SPI, não do data-control.
    fn locate(&self) -> Result<Option<Anchor>, BackendError> {
        Err(BackendError::MissingResource)
    }
}

impl PasteInjector for LiveConnection {
    /// Injeção de teclas exige `zwp_virtual_keyboard_manager_v1` com destino
    /// verificado; ainda não ligada nesta etapa.
    fn paste(&mut self, _target: &VerifiedTarget, _keys: Shortcut) -> Result<(), BackendError> {
        Err(BackendError::PermissionDenied)
    }
}

impl BackendSet for LiveConnection {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            background_read: true,
            publish: true,
            ..Capabilities::default()
        }
    }
}

// --- Dispatch ----------------------------------------------------------------

impl Dispatch<wl_registry::WlRegistry, ()> for Session {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &(),
        _connection: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
        else {
            return;
        };
        match interface.as_str() {
            MANAGER if state.manager.is_none() => {
                // Nunca vincular acima da versão que este cliente conhece; o
                // `bind` gerado recebe `(name, version)` na ordem do XML.
                let clamped = version.min(manager_version());
                state.manager =
                    Some(registry.bind::<ZwlrDataControlManagerV1, _, _>(name, clamped, qh, ()));
            }
            SEAT if state.device.is_none() => {
                state.seat = Some((name, version.min(9)));
            }
            _ => {}
        }
        // Tenta montar o device a cada global: a ordem do registro é arbitrária.
        if state.device.is_none() {
            if let (Some(manager), Some((name, version))) = (state.manager.clone(), state.seat) {
                let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version, qh, ());
                state.device = Some(manager.get_data_device(&seat, qh, ()));
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Session {
    fn event(
        _state: &mut Self,
        _seat: &wl_seat::WlSeat,
        _event: wl_seat::Event,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for Session {
    fn event(
        _state: &mut Self,
        _manager: &ZwlrDataControlManagerV1,
        _event: <ZwlrDataControlManagerV1 as Proxy>::Event,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for Session {
    fn event(
        state: &mut Self,
        _device: &ZwlrDataControlDeviceV1,
        event: DeviceEvents,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            DeviceEvents::DataOffer { id: offer } => {
                // Os MIME types chegam nos eventos seguintes da própria oferta;
                // só anunciamos ao daemon quando chegar `selection`.
                state.mimes.entry(offer.id().to_string()).or_default();
            }
            DeviceEvents::Selection { id } => {
                match id {
                    Some(offer) => {
                        let mimes = state
                            .mimes
                            .remove(&offer.id().to_string())
                            .unwrap_or_default();
                        // A oferta anterior deve ser destruída (RFC do protocolo).
                        if let Some((_, old_offer, _)) = state.current_offer.take() {
                            old_offer.destroy();
                        }
                        if state.awaiting_own_selection {
                            // Eco da nossa própria publicação: o item já está
                            // no histórico (e acabou de ser tocado pelo motor).
                            state.awaiting_own_selection = false;
                            state.current_offer = Some((state.generation + 1, offer, mimes));
                            state.generation += 1;
                            return;
                        }
                        state.generation += 1;
                        let generation = state.generation;
                        let mimes_for_event = if mimes.is_empty() {
                            vec![MIME_TEXT.to_string()]
                        } else {
                            mimes.clone()
                        };
                        state.current_offer = Some((generation, offer, mimes));
                        if let Some(events) = &state.events {
                            let _ = events.send(ClipboardEvent::Offer {
                                mime_types: mimes_for_event,
                                generation,
                            });
                        }
                    }
                    None => {
                        if state.awaiting_own_selection {
                            state.awaiting_own_selection = false;
                        }
                        state.generation += 1;
                        if let Some(events) = &state.events {
                            let _ = events.send(ClipboardEvent::Empty {
                                generation: state.generation,
                            });
                        }
                    }
                }
            }
            DeviceEvents::PrimarySelection { id } => {
                // Clipboard primária (botão do meio) não entra no histórico, mas
                // a oferta anterior deve ser destruída a cada `primary_selection`.
                if let Some(old) = state.current_primary.take() {
                    old.destroy();
                }
                if let Some(proxy) = id {
                    state.mimes.remove(&proxy.id().to_string());
                    state.current_primary = Some(proxy);
                }
            }
            DeviceEvents::Finished => state.done = true,
        }
    }

    // `data_offer` cria a oferta; o cliente precisa saber o user-data do filho.
    wayland_client::event_created_child!(Session, ZwlrDataControlDeviceV1, [
        crate::data_control::zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for Session {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: OfferEvents,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let OfferEvents::Offer { mime_type } = event;
        state
            .mimes
            .entry(offer.id().to_string())
            .or_default()
            .push(mime_type);
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for Session {
    fn event(
        state: &mut Self,
        source: &ZwlrDataControlSourceV1,
        event: SourceEvents,
        _data: &(),
        _connection: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let owns = match &state.own_source {
            Some(own) => own.id() == source.id(),
            None => false,
        };
        if !owns {
            return;
        }
        match event {
            SourceEvents::Send { mime_type, fd } => {
                if is_text_mime(&mime_type) {
                    if let Some(text) = state.own_text.as_ref() {
                        // `File` toma posse do fd e o fecha exatamente uma vez
                        // ao sair de escopo (EOF para quem está colando).
                        let mut file = std::fs::File::from(fd);
                        let _ = file.write_all(text.as_bytes());
                        let _ = file.flush();
                    }
                }
            }
            SourceEvents::Cancelled => {
                state.own_source = None;
                state.own_text = None;
            }
        }
    }
}

// --- Utilidades ---------------------------------------------------------------

fn is_text_mime(mime: &str) -> bool {
    let base = mime.split(';').next().unwrap_or("").trim();
    base.eq_ignore_ascii_case("text/plain") || base.eq_ignore_ascii_case("utf8_string")
}

fn pick_text_mime(mimes: &[String]) -> Option<&str> {
    mimes
        .iter()
        .find(|m| m.eq_ignore_ascii_case(MIME_TEXT_UTF8))
        .or_else(|| mimes.iter().find(|m| m.eq_ignore_ascii_case(MIME_TEXT)))
        .or_else(|| mimes.iter().find(|m| is_text_mime(m)))
        .map(String::as_str)
}

/// Cria um pipe com as duas pontas fechadas em `O_CLOEXEC`.
fn pipe() -> Result<(OwnedFd, OwnedFd), BackendError> {
    let mut fds = [0i32; 2];
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
    if rc != 0 {
        return Err(BackendError::MissingResource);
    }
    let read = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    let write = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Ok((read, write))
}

/// Versão do data-control que este cliente sabe implementar.
fn manager_version() -> u32 {
    <ZwlrDataControlManagerV1 as Proxy>::interface().version
}

/// Lê o pipe até EOF com limite de tamanho e prazo máximo.
fn read_pipe(fd: OwnedFd, deadline: Duration) -> std::io::Result<Vec<u8>> {
    let start = Instant::now();
    let mut pfd = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let remaining = deadline.checked_sub(start.elapsed()).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "prazo de leitura esgotado")
        })?;
        let ms = remaining.as_millis().clamp(1, 1000) as libc::c_int;
        let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
        if rc == 0 {
            continue;
        }
        if rc < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(std::io::Error::last_os_error());
        }
        let mut file = std::fs::File::from(fd);
        let mut buf = Vec::new();
        let _ = (&mut file).take(MAX_READ_BYTES).read_to_end(&mut buf)?;
        return Ok(buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn mime_escolhido_prefere_texto_utf8_e_cobre_variantes() {
        assert_eq!(
            pick_text_mime(&s(&["image/png", "text/plain", "text/plain;charset=utf-8"])),
            Some(MIME_TEXT_UTF8)
        );
        assert_eq!(
            pick_text_mime(&s(&["image/png", "text/plain"])),
            Some(MIME_TEXT)
        );
        assert_eq!(pick_text_mime(&s(&["UTF8_STRING"])), Some("UTF8_STRING"));
        assert_eq!(pick_text_mime(&s(&["image/png"])), None);
        assert_eq!(pick_text_mime(&[]), None);
    }

    #[test]
    fn deteccao_de_mime_texto_ignora_caixa_e_parametros() {
        assert!(is_text_mime("text/plain;charset=utf-8"));
        assert!(is_text_mime("TEXT/PLAIN"));
        assert!(!is_text_mime("image/png"));
        assert!(!is_text_mime("text/html"));
    }
}
