use thiserror::Error;

/// Unified error hierarchy for Koster P2P multiplayer sessions.
#[derive(Debug, Error)]
pub enum P2pError {
    #[error("Некорректный ключ комнаты: {0}")]
    InvalidRoomKey(String),

    #[error("Не удалось инициализировать P2P-узел: {0}")]
    EndpointInit(String),

    #[error("Не удалось подключиться к комнате друга: {0}")]
    ConnectFailed(String),

    #[error("Ошибка протокола P2P: {0}")]
    Protocol(String),

    #[error("Ошибка ввода-вывода P2P: {0}")]
    Io(#[from] std::io::Error),

    #[error("Локальный LAN-порт Minecraft ещё не открыт")]
    LanPortNotReady,

    #[error("P2P-сессия остановлена")]
    Stopped,

    #[error(transparent)]
    Core(#[from] koster_core::KosterError),
}

pub type Result<T> = std::result::Result<T, P2pError>;
