//! # apple-ble-peripheral
//!
//! BLE peripheral mode for Apple platforms (macOS and iOS) via CoreBluetooth.
//!
//! ## Why this crate exists
//!
//! Popular Rust BLE libraries like [`btleplug`](https://crates.io/crates/btleplug)
//! only support **central** mode on Apple platforms — they can scan for and connect
//! to peripherals, but cannot **be** a peripheral. This crate fills that gap by
//! bridging to CoreBluetooth's `CBPeripheralManager` via Swift.
//!
//! ## What it does
//!
//! - Register custom GATT services with arbitrary characteristics
//! - Advertise as a BLE peripheral
//! - Accept connections from centrals
//! - Receive characteristic writes from centrals
//! - Send notifications and indications to centrals
//!
//! ## Platform support
//!
//! | Platform       | Status    |
//! |---------------|-----------|
//! | macOS 12+     | Supported |
//! | iOS 14+       | Supported |
//! | Linux / Windows | Compile error (use [`bluer`](https://crates.io/crates/bluer) or [`windows`](https://crates.io/crates/windows) instead) |
//!
//! ## Quick start
//!
//! ```rust,no_run
//! use apple_ble_peripheral::*;
//! use uuid::Uuid;
//!
//! # async fn run() -> Result<()> {
//! // Create the peripheral manager
//! let mut peripheral = Peripheral::new()?;
//! peripheral.wait_for_power_on().await?;
//!
//! let svc = Uuid::parse_str("12345678-1234-1234-1234-123456789abc").unwrap();
//! let chr = Uuid::parse_str("12345678-1234-1234-1234-123456789abd").unwrap();
//!
//! // Register a GATT service
//! peripheral.add_service(
//!     ServiceDefinition::new(svc)
//!         .characteristic(chr, Properties::WRITE | Properties::NOTIFY)
//! ).await?;
//!
//! // Advertise
//! peripheral.start_advertising(AdvertisementConfig {
//!     local_name: Some("My Device".into()),
//!     service_uuids: vec![svc],
//! }).await?;
//!
//! // Accept a connection
//! let mut conn = peripheral.accept().await?;
//! while let Some(event) = conn.events.recv().await {
//!     println!("Got write: {:?}", event.data);
//!     conn.notify(chr, b"ack")?;
//! }
//! # Ok(())
//! # }
//! ```

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
compile_error!(
    "apple-ble-peripheral only supports macOS and iOS. \
     On Linux, use the `bluer` crate for BLE peripheral mode."
);

mod error;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod ffi;
mod peripheral;
mod types;

pub use error::{Error, Result};
pub use peripheral::{ManagerState, Peripheral};
pub use types::{
    AdvertisementConfig, CharacteristicDefinition, CharacteristicEvent, Connection, Notifier,
    Properties, ServiceDefinition,
};
