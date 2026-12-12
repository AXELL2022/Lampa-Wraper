//! Общее ядро оболочек Lampa (WinUI 3 и GTK4): всё, что не зависит от окна и WebView.

pub mod commands;
pub mod page;
pub mod player;
#[cfg(target_os = "linux")]
pub mod static_server;
pub mod torrserver;
pub mod tray_settings;
pub mod updater;
pub mod window_state;
