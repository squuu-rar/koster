mod app;
mod icons;
mod theme;
mod views;

use iced::Size;
use tracing_subscriber::EnvFilter;

use crate::app::KosterApp;

fn main() -> iced::Result {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,koster_core=debug,koster_gui=debug"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    tracing::info!("Starting Koster Launcher GUI");

    iced::application(KosterApp::boot, KosterApp::update, KosterApp::view)
        .title(KosterApp::title)
        .theme(KosterApp::theme)
        .window_size(Size::new(1240.0, 820.0))
        .centered()
        .run()
}
