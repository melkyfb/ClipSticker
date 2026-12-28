//! Política de captura e navegação de seleção (RFC §01, §06, §07).

use crate::config::{ignored_app_ids, PrivacyConfig};
use crate::types::{ItemId, ItemSummary};

/// Origem desconhecida é tratada conforme `unknown_source`; IDs ignorados são
/// comparados exatamente.
pub fn should_capture(source_app_id: Option<&str>, config: &PrivacyConfig) -> bool {
    let ignored = ignored_app_ids(config);
    let has_filters = !ignored.is_empty();
    match source_app_id {
        Some(id) => !ignored.contains(id),
        None => match config.unknown_source {
            crate::types::UnknownSourcePolicy::Skip => false,
            crate::types::UnknownSourcePolicy::SkipIfFiltered => !has_filters,
            crate::types::UnknownSourcePolicy::Allow => true,
        },
    }
}

/// Reconhece apenas terminais conhecidos para aplicar `terminal_binding`.
pub fn is_terminal(app_id: &str) -> bool {
    let lower = app_id.to_ascii_lowercase();
    const KNOWN: &[&str] = &[
        "cosmicterm",
        "gnome.terminal",
        "konsole",
        "xfce4-terminal",
        "alacritty",
        "kitty",
        "wezterm",
        "ghostty",
        "tilix",
        "terminator",
        "foot",
        "xterm",
        "urxvt",
    ];
    KNOWN.iter().any(|id| lower.contains(id))
}

/// Abre com o recente mais novo; sem recentes, o primeiro fixado.
pub fn default_selection(summaries: &[ItemSummary]) -> Option<ItemId> {
    summaries
        .iter()
        .find(|s| !s.is_pinned)
        .or_else(|| summaries.first())
        .map(|s| s.id)
}

/// Percorre as duas seções sem circular nas pontas.
pub fn move_selection(
    summaries: &[ItemSummary],
    current: Option<ItemId>,
    delta: isize,
) -> Option<ItemId> {
    if summaries.is_empty() {
        return None;
    }
    let last = summaries.len() - 1;
    let index = match current.and_then(|id| summaries.iter().position(|s| s.id == id)) {
        Some(idx) => idx.saturating_add_signed(delta).min(last),
        None => {
            if delta < 0 {
                last
            } else {
                0
            }
        }
    };
    Some(summaries[index].id)
}

/// Seleciona o vizinho mais próximo após remoção, preservando a seleção atual
/// quando o item removido não era o selecionado.
pub fn selection_after_delete(
    before: &[ItemSummary],
    current: Option<ItemId>,
    deleted: ItemId,
) -> Option<ItemId> {
    let deleted_idx = before.iter().position(|s| s.id == deleted)?;
    let remaining: Vec<ItemId> = before
        .iter()
        .filter(|s| s.id != deleted)
        .map(|s| s.id)
        .collect();
    if let Some(cur) = current {
        if cur != deleted && remaining.contains(&cur) {
            return Some(cur);
        }
    }
    if remaining.is_empty() {
        return None;
    }
    Some(remaining[deleted_idx.min(remaining.len() - 1)])
}
