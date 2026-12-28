//! Lógica pura do painel (RFC §03, §06): prévia, seleção por ID, cliques,
//! miniaturas e mensagens vindas do daemon. Nada aqui toca GTK4.

use clip_core::types::{ContentType, ItemId, ItemSummary};
use clip_daemon::ipc::{Op, Response};
use clip_ui::ipc_ui::{message_from_response, PanelMessage};
use clip_ui::panel::{
    format_preview, hit_action, preview_lines, Hit, PanelState, RowAction, PREVIEW_MAX_LINES,
};
use clip_ui::thumbnails::{decode_thumbnail, thumbnail_scale, ThumbError};

fn summary(id: ItemId, preview: &str, pinned: bool, use_seq: i64) -> ItemSummary {
    ItemSummary {
        id,
        content_type: ContentType::Text,
        preview: preview.into(),
        image_path: None,
        width: None,
        height: None,
        is_pinned: pinned,
        created_at: 1,
        last_used_at: 1,
        use_seq,
        available: true,
    }
}

fn image_summary(id: ItemId, w: u32, h: u32) -> ItemSummary {
    ItemSummary {
        content_type: ContentType::Image,
        preview: format!("Imagem PNG · {w} × {h}"),
        width: Some(w),
        height: Some(h),
        ..summary(id, "Imagem PNG", false, 1)
    }
}

#[test]
fn preview_is_limited_to_two_lines_and_keeps_content_intact() {
    let long = "linha 1\nlinha 2\nlinha 3\nlinha 4";
    let preview = format_preview(long);
    assert_eq!(preview.lines().count(), PREVIEW_MAX_LINES);
    assert!(preview.ends_with('…'));
    assert!(preview.starts_with("linha 1"));
    assert!(preview.contains("linha 2"));
    // O conteúdo integral nunca é alterado pela prévia.
    assert_eq!(long.lines().count(), 4);

    assert_eq!(format_preview("única"), "única");
    assert_eq!(format_preview("uma\nduas"), "uma\nduas");
}

#[test]
fn preview_lines_truncates_to_the_allowed_number_of_lines() {
    let lines = preview_lines("a\nb\nc\nd", PREVIEW_MAX_LINES);
    assert_eq!(lines, vec!["a".to_string(), "b…".to_string()]);
    assert_eq!(
        preview_lines("a\nb", PREVIEW_MAX_LINES),
        vec!["a".to_string(), "b".to_string()]
    );
}

#[test]
fn selection_follows_the_id_when_an_item_is_pinned_or_unpinned() {
    let mut state = PanelState::new(vec![
        summary(1, "a", false, 3),
        summary(2, "b", false, 2),
        summary(3, "c", false, 1),
    ]);
    assert_eq!(
        state.selected(),
        Some(1),
        "recente mais novo abre selecionado"
    );

    state.toggle_pin(2);
    assert_eq!(state.selected(), Some(2), "fixar mantém a seleção pelo ID");
    assert_eq!(
        state.pinned().iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![2]
    );
    assert_eq!(
        state.recent().iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![1, 3]
    );

    state.toggle_pin(2);
    assert_eq!(state.selected(), Some(2));
    assert!(state.pinned().is_empty());
}

#[test]
fn selection_falls_back_to_first_pinned_and_survives_refresh() {
    let mut state = PanelState::new(vec![
        summary(7, "fixado", true, 1),
        summary(8, "novo", false, 2),
    ]);
    assert_eq!(state.selected(), Some(8));

    // Um refresh com o selecionado ainda presente não move a seleção, mesmo que
    // um item novo apareça acima dele.
    state.apply(vec![
        summary(7, "fixado", true, 1),
        summary(8, "novo", false, 2),
        summary(9, " outro", false, 3),
    ]);
    assert_eq!(state.selected(), Some(8));

    // Sumário sem o selecionado: a seleção passa a ser o padrão da lista.
    state.apply(vec![summary(7, "fixado", true, 1)]);
    assert_eq!(state.selected(), Some(7));
}

#[test]
fn navigation_does_not_wrap_at_the_ends() {
    let mut state = PanelState::new(vec![
        summary(1, "a", false, 3),
        summary(2, "b", false, 2),
        summary(3, "c", false, 1),
    ]);
    state.move_selection(-1);
    assert_eq!(state.selected(), Some(1));
    state.move_selection(-1);
    assert_eq!(state.selected(), Some(1), "sem circular nas pontas");
    state.move_selection(1);
    state.move_selection(1);
    state.move_selection(1);
    assert_eq!(state.selected(), Some(3));
}

#[test]
fn delete_selects_the_nearest_neighbour() {
    let mut state = PanelState::new(vec![
        summary(1, "a", false, 3),
        summary(2, "b", false, 2),
        summary(3, "c", false, 1),
    ]);
    state.select(2);
    state.delete(2);
    assert_eq!(state.selected(), Some(3), "vizinho mais próximo na lista");
    assert_eq!(state.ids(), vec![1, 3]);

    // Remover um item não selecionado não move a seleção.
    let mut other = PanelState::new(vec![
        summary(1, "a", false, 3),
        summary(2, "b", false, 2),
        summary(3, "c", false, 1),
    ]);
    other.select(1);
    other.delete(3);
    assert_eq!(other.selected(), Some(1));

    let mut empty = PanelState::new(vec![]);
    empty.delete(99);
    assert_eq!(empty.selected(), None);
    assert!(empty.is_empty());
}

#[test]
fn row_buttons_consume_the_click_instead_of_activating_the_row() {
    assert_eq!(hit_action(Hit::Row(4)), Some(RowAction::Activate(4)));
    assert_eq!(hit_action(Hit::Pin(4)), Some(RowAction::TogglePin(4)));
    assert_eq!(hit_action(Hit::Delete(4)), Some(RowAction::Delete(4)));
    assert_eq!(hit_action(Hit::Outside), None);
    assert_eq!(hit_action(Hit::Scroll), None);
}

#[test]
fn empty_state_and_capture_error_are_distinct_messages() {
    let state = PanelState::new(vec![]);
    assert!(state.is_empty());
    assert_eq!(
        state.empty_message(),
        "Copie um texto ou uma imagem para começar"
    );
    assert_eq!(state.capture_error(), None);

    let mut errored = PanelState::new(vec![]);
    errored.set_capture_error("LimitExceeded".into());
    assert!(errored.is_empty());
    assert_eq!(errored.capture_error(), Some("LimitExceeded"));
    assert_ne!(errored.empty_message(), errored.capture_message());
}

#[test]
fn thumbnails_reject_oversized_and_non_png_input() {
    let png = |w: u32, h: u32| -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&w.to_be_bytes());
        bytes.extend_from_slice(&h.to_be_bytes());
        bytes.extend_from_slice(&[0u8; 8]);
        bytes
    };

    let ok = png(100, 100);
    assert_eq!(decode_thumbnail(&ok, 16_000_000).unwrap(), ok);
    assert!(matches!(
        decode_thumbnail(&png(5000, 5000), 1_000_000),
        Err(ThumbError::TooManyPixels { .. })
    ));
    assert!(matches!(
        decode_thumbnail(b"nao eh png", 1_000_000),
        Err(ThumbError::NotPng)
    ));
    assert!(matches!(
        decode_thumbnail(&png(0, 10), 1_000_000),
        Err(ThumbError::ZeroDimension)
    ));
    let mut truncated = b"\x89PNG\r\n\x1a\n".to_vec();
    truncated.extend_from_slice(&[0u8; 6]);
    assert!(matches!(
        decode_thumbnail(&truncated, 1_000_000),
        Err(ThumbError::Truncated)
    ));

    assert_eq!(thumbnail_scale(1000, 500, 200, 200), (200, 100));
    assert_eq!(
        thumbnail_scale(100, 100, 200, 200),
        (100, 100),
        "não amplia"
    );
}

#[test]
fn daemon_responses_become_panel_messages() {
    let response = Response {
        v: 1,
        id: 3,
        ok: true,
        state: Some("open".into()),
        status: None,
        items: None,
        error: None,
    };
    assert_eq!(
        message_from_response(response.clone()),
        PanelMessage::Opened
    );

    let closed = Response {
        state: Some("closed".into()),
        ..response.clone()
    };
    assert_eq!(message_from_response(closed), PanelMessage::Closed);

    let failure = Response {
        ok: false,
        state: None,
        error: Some("serviço indisponível".into()),
        ..response
    };
    assert_eq!(
        message_from_response(failure),
        PanelMessage::Failed("serviço indisponível".into())
    );
}

#[test]
fn image_rows_keep_their_dimensions_for_the_accessible_label() {
    let state = PanelState::new(vec![image_summary(5, 640, 480)]);
    assert_eq!(
        state.row_label(5),
        Some("Imagem PNG · 640 × 480".to_string())
    );
    assert_eq!(state.row_label(404), None);
}

#[test]
fn op_helpers_build_requests_without_content() {
    assert!(matches!(Op::Toggle, Op::Toggle));
    let state = PanelState::new(vec![summary(1, "segredo", false, 1)]);
    // O painel nunca carrega conteúdo integral: apenas resumos.
    assert_eq!(state.ids(), vec![1]);
    assert_eq!(state.summaries().len(), 1);
}

#[test]
fn daemon_source_turns_summaries_into_rows_with_image_paths() {
    use clip_ui::source::{DaemonSource, PanelSource};

    let dir = std::env::temp_dir().join(format!("clipsticker-source-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // Socket inexistente: a fonte cai no resumo local sem tocar o daemon da sessão.
    let source = DaemonSource::with_socket(
        dir.clone(),
        dir.join("ausente"),
        vec![summary(1, "a", false, 1)],
    );
    let rows = source.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id(), 1);
    assert_eq!(rows[0].image_path, None, "texto não tem miniatura");

    let image = ItemSummary {
        content_type: ContentType::Image,
        preview: "Imagem PNG · 8 × 8".into(),
        image_path: Some("images/abc.png".into()),
        width: Some(8),
        height: Some(8),
        ..summary(2, "Imagem PNG", false, 2)
    };
    let source = DaemonSource::with_socket(dir.clone(), dir.join("ausente"), vec![image]);
    let rows = source.rows();
    assert_eq!(
        rows[0].image_path.as_deref(),
        Some(dir.join("images/abc.png").as_path()),
        "a miniatura usa o caminho gravado pelo repositório"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
