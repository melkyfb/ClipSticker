use clip_backends::mock::{MockBackend, MockController};
use clip_core::config::{Config, HistoryConfig, PasteConfig, PrivacyConfig};
use clip_core::db::Repository;
use clip_core::types::{
    BackendError, ClipboardPayload, ContentType, PasteMode, UnknownSourcePolicy, VerifiedTarget,
};
use clip_daemon::state::{Engine, EngineResponse};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(format!(
            "/tmp/opencode/clipsticker-engine-{}-{label}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl TempDir {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn config() -> Config {
    Config::default()
}

fn text(s: &str) -> ClipboardPayload {
    ClipboardPayload::Text(s.to_string())
}

fn target(app_id: &str) -> VerifiedTarget {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    VerifiedTarget {
        app_id: app_id.into(),
        issued_at_ms: now,
        expires_at_ms: now + 60_000,
    }
}

fn engine(dir: &TempDir, config: Config) -> (Engine, MockController) {
    let repo = Repository::open(dir.path()).unwrap();
    let (backend, ctrl) = MockBackend::new();
    (Engine::new(repo, config, Box::new(backend)), ctrl)
}

#[test]
fn rf01_captures_with_panel_closed_and_reports_summaries() {
    let dir = TempDir::new("rf01");
    let (mut eng, ctrl) = engine(&dir, config());
    assert!(!eng.is_panel_open());
    let gen = eng.generation();
    let response = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("texto fictício"), gen),
        text("texto fictício"),
        Some("org.example.Editor"),
        gen,
    );
    assert!(matches!(response, EngineResponse::Captured { .. }));
    let EngineResponse::Captured { id, summaries } = response else {
        unreachable!()
    };
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].id, id);
    assert_eq!(summaries[0].preview, "texto fictício");
}

#[test]
fn t05_own_echo_is_ignored_but_external_identical_copy_renews_recency() {
    let dir = TempDir::new("t05");
    let (mut eng, ctrl) = engine(&dir, config());
    let gen = eng.generation();
    let external = ctrl.emit_offer_with_payload(text("A"), gen);
    let first = eng.handle_capture(external.clone(), text("A"), Some("org.example.A"), gen);
    let EngineResponse::Captured { id: first_id, .. } = first else {
        panic!("{first:?}")
    };
    let seq_before = eng.status().recent_count;
    assert_eq!(seq_before, 1);

    // Segunda cópia idêntica de origem externa renova a recência sem duplicar.
    let gen = eng.generation();
    let second = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("A"), gen),
        text("A"),
        Some("org.example.B"),
        gen,
    );
    let EngineResponse::Captured { id: second_id, .. } = second else {
        panic!("{second:?}")
    };
    assert_eq!(first_id, second_id);
    assert_eq!(eng.status().recent_count, 1);

    let gen = eng.generation();
    let EngineResponse::Published { offer, .. } = eng.activate(first_id, gen) else {
        panic!("ativação falhou")
    };
    // O eco da própria publicação não é gravado nem altera a recência.
    let before_echo = eng.status().recent_count;
    // A ativação atualiza a recência uma vez; o eco não deve gerar nova captura.
    assert!(matches!(
        eng.handle_capture(offer.clone(), text("A"), Some("org.example.B"), gen),
        EngineResponse::Ignored
    ));
    assert_eq!(eng.status().recent_count, before_echo);
    assert!(ctrl.publications().len() == 1);
    let _ = external;
}

#[test]
fn rf09_t10_pause_cancels_inflight_read_blocks_writes_and_resume_ignores_old_selection() {
    let dir = TempDir::new("pause");
    let (mut eng, ctrl) = engine(&dir, config());
    let gen_before_pause = eng.generation();
    assert!(matches!(eng.set_paused(true), EngineResponse::State { .. }));
    assert!(eng.is_paused());
    assert!(eng.generation() > gen_before_pause);

    // Leitura que já estava em voo é descartada pela geração.
    assert!(matches!(
        eng.handle_capture(
            ctrl.emit_offer_with_payload(text("durante pausa"), gen_before_pause),
            text("durante pausa"),
            Some("org.example.Editor"),
            gen_before_pause,
        ),
        EngineResponse::Ignored
    ));
    assert_eq!(eng.status().recent_count, 0);

    let gen = eng.generation();
    assert!(matches!(
        eng.handle_capture(
            ctrl.emit_offer_with_payload(text("nova oferta"), gen),
            text("nova oferta"),
            Some("org.example.Editor"),
            gen,
        ),
        EngineResponse::Ignored
    ));
    assert_eq!(eng.status().recent_count, 0);

    eng.set_paused(false);
    // A seleção já presente antes da retomada não é importada retroativamente.
    assert!(matches!(
        eng.handle_capture(
            ctrl.emit_offer_with_payload(text("seleção antiga"), gen),
            text("seleção antiga"),
            Some("org.example.Editor"),
            gen,
        ),
        EngineResponse::Ignored
    ));
    assert_eq!(eng.status().recent_count, 0);

    let gen = eng.generation();
    assert!(matches!(
        eng.handle_capture(
            ctrl.emit_offer_with_payload(text("após retomada"), gen),
            text("após retomada"),
            Some("org.example.Editor"),
            gen,
        ),
        EngineResponse::Captured { .. }
    ));
    assert_eq!(eng.status().recent_count, 1);
}

#[test]
fn privacy_filter_blocks_unknown_source_when_filters_exist() {
    let dir = TempDir::new("privacy");
    let cfg = Config {
        privacy: PrivacyConfig {
            ignored_app_ids: vec!["com.example.Vault".into()],
            unknown_source: UnknownSourcePolicy::SkipIfFiltered,
        },
        ..config()
    };
    let (mut eng, ctrl) = engine(&dir, cfg);
    let gen = eng.generation();
    let offer = ctrl.emit_offer_with_payload(text("segredo"), gen);
    assert!(matches!(
        eng.handle_capture(offer, text("segredo"), None, gen),
        EngineResponse::Ignored
    ));
    assert_eq!(eng.status().recent_count, 0);
}

#[test]
fn rf05_t06_copy_mode_publishes_without_pasting() {
    let dir = TempDir::new("copy");
    let (mut eng, ctrl) = engine(&dir, config());
    let gen = eng.generation();
    let EngineResponse::Captured { id, .. } = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("A"), gen),
        text("A"),
        Some("org.example.Editor"),
        gen,
    ) else {
        panic!("captura falhou")
    };
    eng.set_verified_target(Some(target("org.example.Editor")));
    let EngineResponse::Published { pasted, .. } = eng.activate(id, gen) else {
        panic!("ativação falhou")
    };
    assert!(!pasted);
    assert_eq!(ctrl.publications().len(), 1);
    assert!(ctrl.sent_keys().is_empty());
}

#[test]
fn rf05_t06_focus_change_before_auto_paste_blocks_every_key() {
    let dir = TempDir::new("focus");
    let cfg = Config {
        paste: PasteConfig {
            mode: PasteMode::Auto,
            ..PasteConfig::default()
        },
        ..config()
    };
    let (mut eng, ctrl) = engine(&dir, cfg);
    let gen = eng.generation();
    let EngineResponse::Captured { id, .. } = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("A"), gen),
        text("A"),
        Some("org.example.Editor"),
        gen,
    ) else {
        panic!("captura falhou")
    };

    eng.set_verified_target(Some(target("org.example.Editor")));
    eng.focus_changed();
    let EngineResponse::Published { pasted, .. } = eng.activate(id, gen) else {
        panic!("ativação falhou")
    };
    assert!(!pasted);
    assert_eq!(ctrl.publications().len(), 1);
    assert!(ctrl.sent_keys().is_empty());
    assert_eq!(
        eng.status().last_error_class.as_deref(),
        Some("PasteDenied")
    );
}

#[test]
fn rf05_t06_auto_mode_with_verified_target_sends_exactly_one_shortcut() {
    let dir = TempDir::new("auto");
    let cfg = Config {
        paste: PasteConfig {
            mode: PasteMode::Auto,
            ..PasteConfig::default()
        },
        ..config()
    };
    let (mut eng, ctrl) = engine(&dir, cfg);
    let gen = eng.generation();
    let EngineResponse::Captured { id, .. } = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("A"), gen),
        text("A"),
        Some("org.example.Editor"),
        gen,
    ) else {
        panic!("captura falhou")
    };
    eng.set_verified_target(Some(target("org.example.Editor")));
    let EngineResponse::Published { pasted, .. } = eng.activate(id, gen) else {
        panic!("ativação falhou")
    };
    assert!(pasted, "status: {}", eng.status());
    assert_eq!(ctrl.publications().len(), 1);
    assert_eq!(ctrl.sent_keys().len(), 1);
    assert!(!ctrl.sent_keys()[0].shift);
}

#[test]
fn auto_mode_uses_terminal_binding_for_recognized_terminal() {
    let dir = TempDir::new("terminal");
    let cfg = Config {
        paste: PasteConfig {
            mode: PasteMode::Auto,
            ..PasteConfig::default()
        },
        ..config()
    };
    let (mut eng, ctrl) = engine(&dir, cfg);
    let gen = eng.generation();
    let EngineResponse::Captured { id, .. } = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("ls -la"), gen),
        text("ls -la"),
        Some("com.system76.CosmicTerm"),
        gen,
    ) else {
        panic!("captura falhou")
    };
    eng.set_verified_target(Some(target("com.system76.CosmicTerm")));
    let EngineResponse::Published { pasted, .. } = eng.activate(id, gen) else {
        panic!("ativação falhou")
    };
    assert!(pasted);
    assert_eq!(ctrl.sent_keys().len(), 1);
    assert!(ctrl.sent_keys()[0].shift);
}

#[test]
fn publish_failure_keeps_selection_and_allows_retry() {
    let dir = TempDir::new("publish_err");
    let (mut eng, ctrl) = engine(&dir, config());
    let gen = eng.generation();
    let EngineResponse::Captured { id, .. } = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("A"), gen),
        text("A"),
        Some("org.example.Editor"),
        gen,
    ) else {
        panic!("captura falhou")
    };

    ctrl.set_error(Some(BackendError::PermissionDenied));
    assert!(matches!(eng.activate(id, gen), EngineResponse::Error(_)));
    assert_eq!(
        eng.status().last_error_class.as_deref(),
        Some("PermissionDenied")
    );
    ctrl.set_error(None);
    assert!(matches!(
        eng.activate(id, gen),
        EngineResponse::Published { .. }
    ));
}

#[test]
fn second_activation_is_blocked_while_first_is_pending() {
    let dir = TempDir::new("pending");
    let (mut eng, ctrl) = engine(&dir, config());
    let gen = eng.generation();
    let EngineResponse::Captured { id, .. } = eng.handle_capture(
        ctrl.emit_offer_with_payload(text("A"), gen),
        text("A"),
        Some("org.example.Editor"),
        gen,
    ) else {
        panic!("captura falhou")
    };

    let (entered, release) = ctrl.set_publish_gate();
    let shared = std::sync::Arc::new(std::sync::Mutex::new(eng));
    let first_shared = std::sync::Arc::clone(&shared);
    let first = thread::spawn(move || first_shared.lock().unwrap().activate(id, gen));
    entered.recv().unwrap();
    // Com a primeira ativação pendente, o motor está bloqueado para nova ativação.
    assert!(matches!(
        shared.try_lock(),
        Err(std::sync::TryLockError::WouldBlock)
    ));
    release.send(()).unwrap();
    assert!(matches!(
        first.join().unwrap(),
        EngineResponse::Published { .. }
    ));
    assert!(matches!(
        shared.lock().unwrap().activate(id, gen),
        EngineResponse::Published { .. }
    ));
}

#[test]
fn invalid_config_starts_paused_with_failing_key_in_status() {
    let dir = TempDir::new("badcfg");
    let repo = Repository::open(dir.path()).unwrap();
    let bad = clip_core::parse_config("[privacy]\ncollect_telemetry = true\n").unwrap_err();
    let (backend, _ctrl) = MockBackend::new();
    let eng = Engine::new_paused(repo, config(), Box::new(backend), bad.to_string());
    assert!(eng.is_paused());
    let status = eng.status();
    assert!(status
        .last_error_class
        .unwrap()
        .contains("collect_telemetry"));
}

#[test]
fn missing_png_item_is_not_activated() {
    let dir = TempDir::new("missing");
    let cfg = HistoryConfig {
        max_recent: 5,
        ..HistoryConfig::default()
    };
    let mut repo = Repository::open(dir.path()).unwrap();
    let img = ClipboardPayload::Image {
        bytes: {
            let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
            b.extend_from_slice(&13u32.to_be_bytes());
            b.extend_from_slice(b"IHDR");
            b.extend_from_slice(&8u32.to_be_bytes());
            b.extend_from_slice(&8u32.to_be_bytes());
            b.extend_from_slice(&[8, 2, 0, 0, 0]);
            b.extend_from_slice(&0u32.to_be_bytes());
            b.extend_from_slice(b"IEND");
            b
        },
        width: 8,
        height: 8,
    };
    let item = repo.insert_or_touch(&img, &cfg, 1).unwrap();
    let rel = item.image_path.unwrap();
    fs::remove_file(dir.path().join(rel)).unwrap();
    assert_eq!(item.content_type, ContentType::Image);
    // Motor separado reabre o repositório e percebe o arquivo ausente.
    let (mut eng2, _ctrl2) = engine(&dir, config());
    assert!(matches!(
        eng2.activate(item.id, eng2.generation()),
        EngineResponse::Error(_)
    ));
}
