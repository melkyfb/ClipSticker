//! Superfície GTK4 + layer-shell do painel (RFC §03, §05).
//!
//! Compilada apenas com a feature `gtk-panel`, porque depende das bibliotecas
//! GTK4 e `gtk4-layer-shell` do sistema. A lógica de apresentação — seleção por
//! ID, prévia de duas linhas, cliques e validação de miniaturas — vive em
//! [`crate::panel`] e [`crate::thumbnails`], testada sem GTK.

use crate::panel::{hit_action, Hit, PanelState, RowAction};
use crate::thumbnails;
use clip_core::types::{ContentType, ItemId, ItemSummary};
use gtk::glib::Propagation;
use gtk::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const PANEL_WIDTH: i32 = 360;
const PANEL_HEIGHT: i32 = 300;
const THUMB_MAX_PIXELS: u32 = 16_000_000;
const THUMB_BOX: i32 = 48;
const MARGIN: i32 = 12;
const PREVIEW_CHARS: usize = 28;

/// Uma linha da lista: resumo do daemon e, quando aplicável, o PNG em disco.
#[derive(Debug, Clone)]
pub struct Row {
    pub summary: ItemSummary,
    pub image_path: Option<PathBuf>,
}

impl Row {
    pub fn from_summary(summary: ItemSummary) -> Self {
        Self {
            summary,
            image_path: None,
        }
    }

    pub fn id(&self) -> ItemId {
        self.summary.id
    }
}

/// Fonte de resumos do painel. O painel nunca carrega conteúdo integral: a
/// ativação envia o ID ao daemon.
pub trait PanelSource {
    fn rows(&self) -> Vec<Row>;
}

/// Fonte estática usada na partida e nos testes de sessão simulada.
#[derive(Debug, Default, Clone)]
pub struct StaticSource {
    rows: Vec<Row>,
}

impl StaticSource {
    pub fn new(rows: Vec<Row>) -> Self {
        Self { rows }
    }
}

impl PanelSource for StaticSource {
    fn rows(&self) -> Vec<Row> {
        self.rows.clone()
    }
}

struct Inner {
    window: gtk::ApplicationWindow,
    list: gtk::ListBox,
    state: PanelState,
    empty_label: gtk::Label,
    error_label: gtk::Label,
    footer: gtk::Label,
    source: Box<dyn PanelSource>,
}

/// Painel: janela layer-shell, lista e estado de seleção.
#[derive(Clone)]
pub struct Panel {
    inner: Rc<RefCell<Inner>>,
}

impl Panel {
    /// Constrói a superfície; `source` fornece os resumos exibidos.
    pub fn new(app: &gtk::Application, source: Box<dyn PanelSource>) -> Self {
        let window = gtk::ApplicationWindow::new(app);
        window.set_title("ClipSticker");
        window.set_decorated(false);
        window.set_resizable(false);
        window.set_default_size(PANEL_WIDTH, PANEL_HEIGHT);
        window.add_css_class("clipsticker-panel");
        apply_theme();
        init_layer(&window);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("clipsticker-surface");

        let empty_label = gtk::Label::new(Some("Copie um texto ou uma imagem para começar"));
        empty_label.add_css_class("clipsticker-empty");
        empty_label.set_wrap(true);
        empty_label.set_justify(gtk::Justification::Center);
        root.append(&empty_label);

        let error_label = gtk::Label::new(Some(""));
        error_label.add_css_class("clipsticker-error");
        error_label.set_wrap(true);
        error_label.set_visible(false);
        root.append(&error_label);

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_vexpand(true);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        scroller.set_child(Some(&list));
        root.append(&scroller);

        let footer = gtk::Label::new(Some("Enter Copiar · Esc Fechar"));
        footer.set_xalign(0.0);
        footer.add_css_class("clipsticker-section");
        root.append(&footer);

        window.set_child(Some(&root));

        let inner = Rc::new(RefCell::new(Inner {
            window: window.clone(),
            list: list.clone(),
            state: PanelState::default(),
            empty_label: empty_label.clone(),
            error_label: error_label.clone(),
            footer,
            source,
        }));
        let panel = Panel {
            inner: Rc::clone(&inner),
        };
        panel.rebuild();
        panel.install_keys();
        panel.install_clicks();
        panel
    }

    pub fn window(&self) -> gtk::ApplicationWindow {
        self.inner.borrow().window.clone()
    }

    pub fn state(&self) -> PanelState {
        self.inner.borrow().state.clone()
    }

    pub fn selected(&self) -> Option<ItemId> {
        self.inner.borrow().state.selected()
    }

    /// Recarrega os resumos preservando a seleção pelo ID.
    pub fn refresh(&self) {
        let rows = self.inner.borrow().source.rows();
        let summaries: Vec<ItemSummary> = rows.iter().map(|row| row.summary.clone()).collect();
        self.inner.borrow_mut().state.apply(summaries);
        self.rebuild();
    }

    pub fn set_capture_error(&self, cause: String) {
        self.inner.borrow_mut().state.set_capture_error(cause);
        self.rebuild();
    }

    pub fn select(&self, id: ItemId) {
        if self.inner.borrow_mut().state.select(id) {
            self.rebuild();
        }
    }

    /// Percorre as duas seções sem circular nas pontas.
    pub fn move_selection(&self, delta: isize) {
        self.inner.borrow_mut().state.move_selection(delta);
        self.rebuild();
    }

    pub fn toggle_pin(&self, id: ItemId) {
        self.inner.borrow_mut().state.toggle_pin(id);
        self.rebuild();
    }

    pub fn delete(&self, id: ItemId) {
        self.inner.borrow_mut().state.delete(id);
        self.rebuild();
    }

    /// Aplica a ação de uma linha. Os botões da linha nunca chegam aqui como
    /// ativação: o clique é consumido no próprio botão.
    pub fn activate(&self, action: RowAction) {
        match action {
            RowAction::Activate(id) => {
                // A cópia é feita pelo daemon, que lê o conteúdo integral.
                let _ = crate::ipc_ui::activate(id);
                self.close();
            }
            RowAction::TogglePin(id) => self.toggle_pin(id),
            RowAction::Delete(id) => self.delete(id),
        }
    }

    /// Fecha sem alterar a seleção do sistema externo (RFC §03).
    pub fn close(&self) {
        self.inner.borrow().window.close();
    }

    fn rebuild(&self) {
        let (list, empty_label, error_label, footer) = {
            let inner = self.inner.borrow();
            (
                inner.list.clone(),
                inner.empty_label.clone(),
                inner.error_label.clone(),
                inner.footer.clone(),
            )
        };

        while let Some(row) = list.row_at_index(0) {
            list.remove(&row);
        }

        let (rows, empty, error, selected) = {
            let inner = self.inner.borrow();
            let rows = inner.source.rows();
            let error = if inner.state.capture_error().is_some() {
                Some(inner.state.capture_message())
            } else {
                None
            };
            (rows, inner.state.is_empty(), error, inner.state.selected())
        };

        for row in &rows {
            list.append(&self.build_row(row));
        }

        empty_label.set_visible(empty && error.is_none());
        match error {
            Some(message) => {
                error_label.set_visible(true);
                error_label.set_text(&message);
            }
            None => error_label.set_visible(false),
        }

        footer.set_text(match selected {
            Some(_) => "Enter Copiar · Ctrl+P Fixar · Delete Remover · Esc Fechar",
            None => "Esc Fechar",
        });

        if let Some(id) = selected {
            if let Some(index) = rows.iter().position(|row| row.id() == id) {
                if let Some(row) = list.row_at_index(index as i32) {
                    list.select_row(Some(&row));
                }
            }
        }
    }

    fn build_row(&self, row: &Row) -> gtk::ListBoxRow {
        let line = gtk::ListBoxRow::new();
        line.add_css_class("clipsticker-row");
        line.set_activatable(true);

        let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        box_.set_margin_start(4);
        box_.set_margin_end(4);

        if row.summary.content_type == ContentType::Image {
            let image = gtk::Image::new();
            image.set_pixel_size(THUMB_BOX);
            image.set_accessible_role(gtk::AccessibleRole::Img);
            if let Some(path) = &row.image_path {
                load_thumbnail(path.clone(), image.clone());
            }
            box_.append(&image);
        }

        let label = gtk::Label::new(Some(&row.summary.preview));
        label.set_wrap(true);
        label.set_xalign(0.0);
        label.set_max_width_chars(PREVIEW_CHARS as i32);
        label.set_lines(2);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_hexpand(true);
        label.set_name("clipsticker-preview");
        label.set_accessible_role(gtk::AccessibleRole::Label);
        box_.append(&label);

        let id = row.id();
        let pinned = row.summary.is_pinned;
        // Estado de fixação também por forma e texto, nunca apenas por cor.
        let pin = gtk::Button::with_label(if pinned { "◆" } else { "◇" });
        pin.add_css_class("clipsticker-rowaction");
        pin.set_tooltip_text(if pinned {
            Some("Desafixar item")
        } else {
            Some("Fixar item")
        });
        pin.set_accessible_role(gtk::AccessibleRole::Button);
        {
            let panel = self.clone();
            pin.connect_clicked(move |_| {
                // O clique no botão é consumido aqui: a linha não é ativada.
                panel.activate(hit_action(Hit::Pin(id)).unwrap_or(RowAction::TogglePin(id)));
            });
        }
        box_.append(&pin);

        let remove = gtk::Button::with_label("×");
        remove.add_css_class("clipsticker-rowaction");
        remove.set_tooltip_text(Some("Remover do histórico"));
        remove.set_accessible_role(gtk::AccessibleRole::Button);
        {
            let panel = self.clone();
            remove.connect_clicked(move |_| {
                panel.activate(hit_action(Hit::Delete(id)).unwrap_or(RowAction::Delete(id)));
            });
        }
        box_.append(&remove);

        line.set_child(Some(&box_));
        line
    }

    fn install_keys(&self) {
        let controller = gtk::EventControllerKey::new();
        let panel = self.clone();
        controller.connect_key_pressed(move |_, key, _, modifiers| {
            let ctrl = modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            match (key, ctrl) {
                (gtk::gdk::Key::Escape, _) => panel.close(),
                (gtk::gdk::Key::Up, _) => panel.move_selection(-1),
                (gtk::gdk::Key::Down, _) => panel.move_selection(1),
                (gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter, false) => {
                    if let Some(id) = panel.selected() {
                        panel.activate(RowAction::Activate(id));
                    }
                }
                (gtk::gdk::Key::p | gtk::gdk::Key::P, true) => {
                    if let Some(id) = panel.selected() {
                        panel.activate(RowAction::TogglePin(id));
                    }
                }
                (gtk::gdk::Key::Delete, _) => {
                    if let Some(id) = panel.selected() {
                        panel.activate(RowAction::Delete(id));
                    }
                }
                _ => return Propagation::Proceed,
            }
            Propagation::Stop
        });
        self.inner.borrow().window.add_controller(controller);
    }

    fn install_clicks(&self) {
        let panel = self.clone();
        self.inner
            .borrow()
            .list
            .connect_row_selected(move |_, row| {
                let Some(index) = row.map(|row| row.index()).filter(|index| *index >= 0) else {
                    return;
                };
                let rows = panel.inner.borrow().source.rows();
                if let Some(row) = rows.get(index as usize) {
                    panel.select(row.id());
                }
            });
    }
}

fn apply_theme() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_data(include_str!("theme.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn init_layer(window: &gtk::ApplicationWindow) {
    window.init_layer_shell();
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.set_anchor(Edge::Bottom, true);
    window.set_namespace(Some("clipsticker"));
    window.set_margin(Edge::Left, MARGIN);
    window.set_margin(Edge::Right, MARGIN);
    window.set_margin(Edge::Bottom, MARGIN);
    window.set_exclusive_zone(0);
}

/// Valida a miniatura fora da thread gráfica e devolve o resultado ao loop do
/// GTK4 (RFC §03).
fn load_thumbnail(path: PathBuf, image: gtk::Image) {
    std::thread::spawn(move || {
        let valid = std::fs::read(&path)
            .ok()
            .and_then(|bytes| thumbnails::decode_thumbnail(&bytes, THUMB_MAX_PIXELS).ok())
            .is_some();
        if !valid {
            return;
        }
        let context = gtk::glib::MainContext::default();
        context.invoke(move || {
            image.set_from_file(Some(path.as_path()));
        });
    });
}

/// Caminho do PNG de um item no diretório de dados.
pub fn image_path(data_dir: &Path, item: &ItemSummary) -> Option<PathBuf> {
    match item.content_type {
        ContentType::Image => Some(data_dir.join("images").join(format!("{}.png", item.id))),
        ContentType::Text => None,
    }
}

/// Abre a aplicação GTK4 com o painel.
pub fn run(app: &gtk::Application) {
    let panel = Panel::new(app, Box::new(StaticSource::default()));
    panel.window().present();
}
