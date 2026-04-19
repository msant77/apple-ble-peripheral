//! Error types for apple-ble-peripheral.

/// Errors returned by peripheral operations.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The BLE adapter is powered off or unavailable.
    #[error("Bluetooth is powered off or unavailable")]
    AdapterUnavailable,

    /// CoreBluetooth is in an unsupported state.
    #[error("CoreBluetooth state: {0}")]
    InvalidState(String),

    /// GATT service registration failed.
    #[error("failed to register GATT service: {0}")]
    ServiceRegistration(String),

    /// Advertising failed to start.
    #[error("advertising failed: {0}")]
    Advertising(String),

    /// A notification or indication could not be sent.
    #[error("notify/indicate failed: {0}")]
    Notify(String),

    /// No central is connected or the connection was lost.
    #[error("not connected")]
    NotConnected,

    /// The peripheral has been dropped or the bridge is torn down.
    #[error("peripheral closed")]
    Closed,

    /// This platform does not support peripheral mode.
    #[error("peripheral mode not supported on this platform")]
    PlatformNotSupported,

    /// An internal FFI error.
    #[error("FFI error: {0}")]
    Ffi(String),
}

/// Result alias for peripheral operations.
pub type Result<T> = std::result::Result<T, Error>;
