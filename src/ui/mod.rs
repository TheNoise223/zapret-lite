pub mod lists;
pub mod logs;
pub mod markdown;
pub mod overview;
pub mod settings;
pub mod simple;
#[cfg(feature = "spotify-rpc")]
pub mod spotify_guide;
pub mod state;
pub mod strategies;
pub mod theme;
pub mod updates;
pub mod worker;

use std::time::Instant;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum Tab {
    Overview,
    Strategies,
    Lists,
    Settings,
    Logs,
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    ShutdownDaemon,
    ClearAutoList,
    InstallUpdate { tag: String, url: String },
    SwitchListWhileDirty { target: String },
}

#[derive(Debug, Clone)]
pub struct ToastItem {
    pub message: String,
    pub is_error: bool,
    pub created_at: Instant,
}
