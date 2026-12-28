use clip_backends::mock::MockBackend;
use clip_backends::traits::{BackendSet, ClipboardProvider, PasteInjector};
use clip_core::types::{
    BackendError, Capabilities, ClipboardEvent, Item, Shortcut, VerifiedTarget,
};
use std::sync::mpsc;

fn item(id: i64, text: &str) -> Item {
    Item {
        id,
        content_type: clip_core::types::ContentType::Text,
        text_content: Some(text.to_string()),
        image_path: None,
        content_hash: "0".repeat(64),
        is_pinned: false,
        created_at: 1,
        last_used_at: 1,
        use_seq: 1,
        available: true,
    }
}

fn target(now_ms: i64) -> VerifiedTarget {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = if now_ms == 0 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    } else {
        now_ms
    };
    VerifiedTarget {
        app_id: "org.example.Editor".into(),
        issued_at_ms: now,
        expires_at_ms: now + 60_000,
    }
}

#[test]
fn offer_publish_produces_active_offer_id_and_records_publication() {
    let (mut backend, ctrl) = MockBackend::new();
    let (tx, rx) = mpsc::channel();
    backend.watch(tx).unwrap();

    ctrl.emit_offer(vec!["text/plain;charset=utf-8".into()], 1);
    let event = rx.try_recv().unwrap();
    match event {
        ClipboardEvent::Offer {
            mime_types,
            generation,
        } => {
            assert_eq!(mime_types, vec!["text/plain;charset=utf-8"]);
            assert_eq!(generation, 1);
        }
        other => panic!("esperado Offer, recebido {other:?}"),
    }

    let published = backend.publish(&item(7, "texto")).unwrap();
    assert_eq!(published.0, ctrl.active_offer().unwrap().0);
    assert_eq!(ctrl.publications(), vec![published.clone()]);
    ctrl.emit_offer(vec!["text/plain;charset=utf-8".into()], 2);
    assert!(matches!(
        rx.try_recv(),
        Ok(ClipboardEvent::Offer { generation: 2, .. })
    ));
}

#[test]
fn focus_change_invalidates_verified_target_and_blocks_paste() {
    let (mut backend, ctrl) = MockBackend::new();
    let t = target(10_000);
    ctrl.set_verified_target(t.clone());
    assert!(t.is_valid_at(11_000));

    ctrl.focus_changed();
    assert!(ctrl.verified_target().is_none());
    let err = backend.paste(&t, Shortcut::ctrl_v()).unwrap_err();
    assert_eq!(err, BackendError::PermissionDenied);
    assert!(ctrl.sent_keys().is_empty());
}

#[test]
fn verified_target_paste_sends_exactly_one_shortcut() {
    let (mut backend, ctrl) = MockBackend::new();
    let t = target(0);
    ctrl.set_verified_target(t.clone());
    backend.paste(&t, Shortcut::ctrl_shift_v()).unwrap();
    assert_eq!(ctrl.sent_keys(), vec![Shortcut::ctrl_shift_v()]);
}

#[test]
fn permission_denied_injection_fails_publish_without_recording() {
    let (mut backend, ctrl) = MockBackend::new();
    ctrl.set_error(Some(BackendError::PermissionDenied));
    let err = backend.publish(&item(1, "segredo")).unwrap_err();
    assert_eq!(err, BackendError::PermissionDenied);
    assert!(ctrl.publications().is_empty());
    assert!(ctrl.active_offer().is_none());
}

#[test]
fn all_backend_error_variants_can_be_injected() {
    let (mut backend, ctrl) = MockBackend::new();
    let (tx, _rx) = mpsc::channel();
    for expected in [
        BackendError::MissingResource,
        BackendError::Timeout,
        BackendError::InvalidOffer,
        BackendError::ConnectionLost,
    ] {
        ctrl.set_error(Some(expected.clone()));
        assert_eq!(backend.watch(tx.clone()).unwrap_err(), expected);
        assert_eq!(backend.publish(&item(1, "x")).unwrap_err(), expected);
        assert_eq!(
            backend.paste(&target(0), Shortcut::ctrl_v()).unwrap_err(),
            expected
        );
    }
}

#[test]
fn read_returns_registered_payload_and_rejects_unknown_offer() {
    use clip_backends::traits::ClipboardProvider;
    use clip_core::types::ClipboardPayload;

    let (mut backend, ctrl) = MockBackend::new();
    let payload = ClipboardPayload::Text("conteúdo da oferta".into());
    let offer = ctrl.emit_offer_with_payload(payload.clone(), 3);
    assert_eq!(backend.read(&offer).unwrap(), payload);
    assert_eq!(
        backend
            .read(&clip_core::types::OfferId("desconhecida".into()))
            .unwrap_err(),
        BackendError::InvalidOffer
    );
}

#[test]
fn read_current_returns_offer_id_and_payload_for_generation() {
    use clip_backends::traits::ClipboardProvider;
    use clip_core::types::ClipboardPayload;

    let (mut backend, ctrl) = MockBackend::new();
    let payload = ClipboardPayload::Text("geração 5".into());
    let offer = ctrl.emit_offer_with_payload(payload.clone(), 5);
    assert_eq!(backend.read_current(5).unwrap(), (offer, payload));
    assert_eq!(
        backend.read_current(6).unwrap_err(),
        BackendError::InvalidOffer
    );
}

#[test]
fn disconnect_clears_capabilities_and_reconnect_re_evaluates_them() {
    let (backend, ctrl) = MockBackend::new();
    let full = Capabilities {
        background_read: true,
        publish: true,
        layer_shell: true,
        anchor: true,
        paste: true,
        global_pointer: true,
    };
    ctrl.reconnect(full);
    assert_eq!(backend.capabilities(), full);

    ctrl.emit_disconnected("compositor reiniciado");
    assert_eq!(backend.capabilities(), Capabilities::default());
    assert!(ctrl.active_offer().is_none());
    assert!(ctrl.verified_target().is_none());

    let reduced = Capabilities {
        background_read: true,
        publish: true,
        ..Capabilities::default()
    };
    ctrl.reconnect(reduced);
    assert_eq!(backend.capabilities(), reduced);
}
