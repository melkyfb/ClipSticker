//! Estado de apresentação do painel: seleção por ID, prévia e ações de linha.
//!
//! O painel nunca carrega conteúdo integral: trabalha apenas com
//! [`ItemSummary`], e a ativação pede o conteúdo ao daemon pelo ID.

use clip_core::policy::{default_selection, move_selection, selection_after_delete};
use clip_core::types::{ItemId, ItemSummary};

/// Máximo de linhas da prévia de texto (RFC §03).
pub const PREVIEW_MAX_LINES: usize = 2;

/// Mensagem do estado vazio, sem conteúdo de área de transferência.
pub const EMPTY_MESSAGE: &str = "Copie um texto ou uma imagem para começar";

pub use crate::ipc_ui::PanelMessage;

/// Ponto de um clique sobre a linha, mapeado para uma ação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Row(ItemId),
    Pin(ItemId),
    Delete(ItemId),
    Outside,
    Scroll,
}

/// Ação decorrente do clique. Os botões da linha consomem o clique, de modo que
/// fixar ou remover nunca aciona a cópia (RFC §03).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Activate(ItemId),
    TogglePin(ItemId),
    Delete(ItemId),
}

pub fn hit_action(hit: Hit) -> Option<RowAction> {
    match hit {
        Hit::Row(id) => Some(RowAction::Activate(id)),
        Hit::Pin(id) => Some(RowAction::TogglePin(id)),
        Hit::Delete(id) => Some(RowAction::Delete(id)),
        Hit::Outside | Hit::Scroll => None,
    }
}

/// Prévia de texto limitada a [`PREVIEW_MAX_LINES`] linhas; o conteúdo integral
/// armazenado não é alterado.
pub fn format_preview(text: &str) -> String {
    preview_lines(text, PREVIEW_MAX_LINES).join("\n")
}

/// Divide `text` em até `max_lines` linhas, marcando a última com `…` quando há
/// conteúdo além do permitido.
pub fn preview_lines(text: &str, max_lines: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Vec::new();
    }
    if lines.len() <= max_lines {
        return lines.into_iter().map(str::to_string).collect();
    }
    let mut out: Vec<String> = lines[..max_lines]
        .iter()
        .map(|l| (*l).to_string())
        .collect();
    let last = out.len() - 1;
    out[last].push('…');
    out
}

/// Estado da lista exibida, estável frente a fixar, desafixar e atualizações.
#[derive(Debug, Clone, Default)]
pub struct PanelState {
    summaries: Vec<ItemSummary>,
    selected: Option<ItemId>,
    capture_error: Option<String>,
}

impl PanelState {
    pub fn new(summaries: Vec<ItemSummary>) -> Self {
        let selected = default_selection(&summaries);
        Self {
            summaries,
            selected,
            capture_error: None,
        }
    }

    pub fn summaries(&self) -> &[ItemSummary] {
        &self.summaries
    }

    pub fn ids(&self) -> Vec<ItemId> {
        self.summaries.iter().map(|s| s.id).collect()
    }

    pub fn selected(&self) -> Option<ItemId> {
        self.selected
    }

    pub fn pinned(&self) -> Vec<&ItemSummary> {
        self.summaries.iter().filter(|s| s.is_pinned).collect()
    }

    pub fn recent(&self) -> Vec<&ItemSummary> {
        self.summaries.iter().filter(|s| !s.is_pinned).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.summaries.is_empty()
    }

    pub fn empty_message(&self) -> &'static str {
        EMPTY_MESSAGE
    }

    pub fn capture_error(&self) -> Option<&str> {
        self.capture_error.as_deref()
    }

    pub fn set_capture_error(&mut self, cause: String) {
        self.capture_error = Some(cause);
    }

    /// Falha de captura é exibida separada do estado vazio, com a causa e a ação
    /// disponível (RFC §03).
    pub fn capture_message(&self) -> String {
        match &self.capture_error {
            Some(cause) => format!("Falha de captura: {cause}. Ajuste os limites em history."),
            None => String::new(),
        }
    }

    pub fn select(&mut self, id: ItemId) -> bool {
        if self.summaries.iter().any(|s| s.id == id) {
            self.selected = Some(id);
            true
        } else {
            false
        }
    }

    /// Percorre as duas seções sem circular nas pontas.
    pub fn move_selection(&mut self, delta: isize) {
        self.selected = move_selection(&self.summaries, self.selected, delta);
    }

    /// Fixa ou desafixa mantendo a seleção pelo ID.
    pub fn toggle_pin(&mut self, id: ItemId) {
        if let Some(summary) = self.summaries.iter_mut().find(|s| s.id == id) {
            summary.is_pinned = !summary.is_pinned;
            self.reorder();
            self.selected = Some(id);
        }
    }

    /// Remove do histórico e seleciona o vizinho mais próximo.
    pub fn delete(&mut self, id: ItemId) {
        let before = std::mem::take(&mut self.summaries);
        self.selected = selection_after_delete(&before, self.selected, id);
        self.summaries = before.into_iter().filter(|s| s.id != id).collect();
    }

    /// Aplica um novo conjunto de resumos preservando a seleção quando o item
    /// selecionado continua presente.
    pub fn apply(&mut self, summaries: Vec<ItemSummary>) {
        let keep = self
            .selected
            .filter(|id| summaries.iter().any(|s| s.id == *id));
        self.summaries = summaries;
        self.selected = keep.or_else(|| default_selection(&self.summaries));
    }

    /// Rótulo acessível da linha: prévia de texto ou dimensões da imagem.
    pub fn row_label(&self, id: ItemId) -> Option<String> {
        self.summaries
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.preview.clone())
    }

    fn reorder(&mut self) {
        self.summaries.sort_by(|a, b| {
            b.is_pinned
                .cmp(&a.is_pinned)
                .then(b.use_seq.cmp(&a.use_seq))
        });
    }
}
