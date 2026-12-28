//! Classificação de capacidades do adaptador Wayland/COSMIC (RFC §04).
//!
//! Interface anunciada sem autorização não é capacidade ativa.

use clip_backends::traits::{AnchorProvider, BackendSet, ClipboardProvider, PasteInjector};
use clip_core::types::{BackendError, Capabilities, Shortcut, VerifiedTarget};
use std::sync::mpsc;
use wayland_cosmic::{probe_capabilities, CosmicBackend};

const DATA_CONTROL: &str = "zwp_linux_data_device_manager_v3";
const LAYER_SHELL: &str = "zwlr_layer_shell_v1";
const LAYER_SHELL_WLR: &str = "wlr_layer_shell_v1";
const DATA_CONTROL_WLR: &str = "zwlr_data_control_manager_v1";
const VIRTUAL_POINTER: &str = "zwp_virtual_pointer_manager_v1";

#[test]
fn announced_interface_without_authorization_is_not_a_capability() {
    // O compositor anuncia as interfaces, mas a sessão não as autorizou.
    let caps = probe_capabilities(
        &[DATA_CONTROL, LAYER_SHELL, VIRTUAL_POINTER],
        &[] as &[&str],
    );
    assert_eq!(
        caps,
        Capabilities::default(),
        "anúncio sem autorização não habilita nada"
    );
}

#[test]
fn authorized_interfaces_become_capabilities() {
    let caps = probe_capabilities(
        &[DATA_CONTROL, LAYER_SHELL, VIRTUAL_POINTER],
        &[DATA_CONTROL, LAYER_SHELL],
    );
    assert!(
        caps.background_read && caps.publish,
        "data-control dá leitura e publicação"
    );
    assert!(caps.layer_shell, "layer-shell dá a superfície do painel");
    assert!(!caps.anchor, "sem AT-SPI não há âncora de texto");
    assert!(!caps.paste, "virtual pointer não injeta teclas");
}

#[test]
fn wlr_variants_are_accepted_outside_cosmic() {
    let caps = probe_capabilities(
        &[DATA_CONTROL_WLR, LAYER_SHELL_WLR],
        &[DATA_CONTROL_WLR, LAYER_SHELL_WLR],
    );
    assert!(caps.background_read && caps.layer_shell);
}

#[test]
fn reconnection_reevaluates_capabilities() {
    let mut backend = CosmicBackend::connect(&[DATA_CONTROL, LAYER_SHELL], &[DATA_CONTROL]);
    assert!(backend.capabilities().background_read);
    assert!(!backend.capabilities().layer_shell);

    // Após reconectar com mais autorização, as capacidades mudam.
    backend.reconnect(&[DATA_CONTROL, LAYER_SHELL], &[DATA_CONTROL, LAYER_SHELL]);
    assert!(backend.capabilities().layer_shell);

    // Perder a autorização revoga a capacidade.
    backend.reconnect(&[DATA_CONTROL], &[DATA_CONTROL]);
    assert!(!backend.capabilities().layer_shell);
    assert!(backend.capabilities().background_read);
}

#[test]
fn xwayland_alone_does_not_grant_access_to_native_clients() {
    // XWayland não comprova acesso a clientes nativos do Wayland.
    let caps = probe_capabilities(&["xwayland", DATA_CONTROL], &[DATA_CONTROL]);
    assert!(caps.background_read);
    assert!(!caps.paste, "XWayland não habilita injeção de teclas");
    assert!(!caps.global_pointer);
}

#[test]
fn unconnected_backend_refuses_every_operation() {
    let mut backend = CosmicBackend::disconnected();
    assert_eq!(backend.capabilities(), Capabilities::default());
    let (tx, _rx) = mpsc::channel();
    assert!(matches!(
        backend.watch(tx),
        Err(BackendError::MissingResource)
    ));
    assert!(matches!(
        backend.read_current(1),
        Err(BackendError::MissingResource)
    ));
}

#[test]
fn paste_requires_authorized_injection_and_a_verified_target() {
    let mut backend = CosmicBackend::connect(&[DATA_CONTROL], &[DATA_CONTROL]);
    let target = VerifiedTarget {
        app_id: "org.example.Editor".into(),
        issued_at_ms: 0,
        expires_at_ms: i64::MAX,
    };
    // Sem capacidade de injeção, nenhuma tecla é enviada.
    assert!(matches!(
        backend.paste(&target, Shortcut::ctrl_v()),
        Err(BackendError::PermissionDenied)
    ));

    backend.set_verified_target(None);
    assert!(matches!(
        backend.paste(&target, Shortcut::ctrl_v()),
        Err(BackendError::PermissionDenied)
    ));
}

#[test]
fn locate_requires_the_anchor_capability() {
    let backend = CosmicBackend::connect(&[DATA_CONTROL], &[DATA_CONTROL]);
    assert!(matches!(
        backend.locate(),
        Err(BackendError::MissingResource)
    ));
}
