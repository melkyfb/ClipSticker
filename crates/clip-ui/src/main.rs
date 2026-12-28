//! Binário do painel: `clipsticker-panel`.
//!
//! Exige a feature `gtk-panel` e as bibliotecas GTK4/layer-shell do sistema.

use gtk::prelude::*;

fn main() -> std::process::ExitCode {
    let app = gtk::Application::builder()
        .application_id("io.github.melkyfb.ClipSticker")
        .build();
    app.connect_activate(clip_ui::gtk_panel::run);
    app.run();
    std::process::ExitCode::SUCCESS
}
