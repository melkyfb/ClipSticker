//! Classificação de capacidades do adaptador X11 (RFC §04).

use clip_backends::traits::{AnchorProvider, BackendSet, ClipboardProvider};
use clip_core::types::{BackendError, Capabilities};
use std::sync::mpsc;
use x11_backend::{probe_capabilities, X11Backend};

#[test]
fn missing_extensions_leave_everything_disabled() {
    assert_eq!(probe_capabilities(&[] as &[&str]), Capabilities::default());
    assert_eq!(probe_capabilities(&["RECORD"]), Capabilities::default());
}

#[test]
fn each_extension_grants_only_its_own_capability() {
    let caps = probe_capabilities(&["XQueryPointer", "XFixes", "XTEST"]);
    assert!(caps.global_pointer, "XQueryPointer dá o ponteiro global");
    assert!(caps.anchor, "XFixes dá a âncora");
    assert!(caps.paste, "XTest injeta teclas");
    assert!(
        !caps.layer_shell,
        "X11 não tem layer-shell: o painel usa a superfície do desktop"
    );
}

#[test]
fn clipboard_needs_the_selection_owner_not_an_extension() {
    // Leitura e publicação dependem de ser dono da seleção, não de extensão.
    let caps = probe_capabilities(&["XTEST"]);
    assert!(!caps.background_read);
    assert!(!caps.publish);
}

#[test]
fn unknown_extensions_are_ignored() {
    let caps = probe_capabilities(&["XTEST", "GLX", "composite"]);
    assert!(caps.paste);
    assert!(!caps.anchor);
}

#[test]
fn unconnected_backend_refuses_operations_and_reports_no_capabilities() {
    let mut backend = X11Backend::disconnected();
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
    assert!(matches!(
        backend.locate(),
        Err(BackendError::MissingResource)
    ));
}

#[test]
fn reconnect_reevaluates_extensions() {
    let mut backend = X11Backend::connect(&["XTEST"]);
    assert!(backend.capabilities().paste);
    assert!(!backend.capabilities().anchor);
    backend.reconnect(&["XTEST", "XFixes"]);
    assert!(backend.capabilities().anchor);
    backend.reconnect(&[]);
    assert!(!backend.capabilities().paste);
}
