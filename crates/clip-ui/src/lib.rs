//! Superfície do painel do ClipSticker.
//!
//! A lógica de apresentação (seleção por ID, prévia, miniaturas e mensagens do
//! daemon) vive em módulos puros, testáveis sem as bibliotecas GTK4. A camada de
//! widgets GTK4/layer-shell é opcional (`gtk-panel`) porque exige as
//! bibliotecas do sistema.

pub mod ipc_ui;
pub mod panel;
pub mod source;
pub mod thumbnails;

#[cfg(feature = "gtk-panel")]
pub mod gtk_panel;
