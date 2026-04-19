//! Public types for defining GATT services and handling connections.

use bytes::Bytes;
use uuid::Uuid;

// ── Characteristic properties ───────────────────────────────────────

/// BLE characteristic properties (bitmask).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Properties(u8);

impl Properties {
    pub const READ: Properties = Properties(0x02);
    pub const WRITE_WITHOUT_RESPONSE: Properties = Properties(0x04);
    pub const WRITE: Properties = Properties(0x08);
    pub const NOTIFY: Properties = Properties(0x10);
    pub const INDICATE: Properties = Properties(0x20);

    /// Whether `self` contains all bits in `other`.
    pub fn contains(self, other: Properties) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Raw value for FFI.
    pub(crate) fn bits(self) -> u8 {
        self.0
    }
}

impl std::ops::BitOr for Properties {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Properties(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Properties {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

// ── Service / characteristic definitions ────────────────────────────

/// Definition of a single GATT characteristic.
#[derive(Clone, Debug)]
pub struct CharacteristicDefinition {
    /// Characteristic UUID.
    pub uuid: Uuid,
    /// Characteristic properties.
    pub properties: Properties,
}

/// Definition of a GATT service to register on the peripheral.
#[derive(Clone, Debug)]
pub struct ServiceDefinition {
    /// Service UUID.
    pub uuid: Uuid,
    /// Whether this is a primary service.
    pub primary: bool,
    /// Characteristics within this service.
    pub characteristics: Vec<CharacteristicDefinition>,
}

impl ServiceDefinition {
    /// Create a new primary service definition.
    pub fn new(uuid: Uuid) -> Self {
        Self {
            uuid,
            primary: true,
            characteristics: Vec::new(),
        }
    }

    /// Add a characteristic to this service.
    pub fn characteristic(mut self, uuid: Uuid, properties: Properties) -> Self {
        self.characteristics.push(CharacteristicDefinition {
            uuid,
            properties,
        });
        self
    }
}

// ── Advertisement configuration ─────────────────────────────────────

/// Configuration for BLE advertising.
#[derive(Clone, Debug, Default)]
pub struct AdvertisementConfig {
    /// Local device name included in the advertisement.
    pub local_name: Option<String>,
    /// Service UUIDs to advertise.
    pub service_uuids: Vec<Uuid>,
}

// ── Connection types ────────────────────────────────────────────────

/// An event received from a connected central.
#[derive(Clone, Debug)]
pub struct CharacteristicEvent {
    /// UUID of the characteristic that was written to.
    pub characteristic_uuid: Uuid,
    /// Data written by the central.
    pub data: Bytes,
    /// Identifier of the central that sent this write.
    pub central_id: String,
}

/// A connected central device.
///
/// Provides a channel for receiving writes from the central and
/// methods for sending notifications/indications back.
pub struct Connection {
    /// Receive writes from the central.
    pub events: tokio::sync::mpsc::Receiver<CharacteristicEvent>,
    /// Identifier of the connected central.
    pub central_id: String,
    /// Internal handle for sending notifications.
    pub(crate) notify_handle: NotifyHandle,
}

impl Connection {
    /// Send a notification on a characteristic to this central.
    pub fn notify(&self, characteristic: Uuid, data: &[u8]) -> crate::Result<()> {
        self.notify_handle.send(characteristic, data, false)
    }

    /// Send an indication on a characteristic to this central.
    pub fn indicate(&self, characteristic: Uuid, data: &[u8]) -> crate::Result<()> {
        self.notify_handle.send(characteristic, data, true)
    }

    /// Split the connection into an event receiver and a notifier.
    ///
    /// This is useful when you need to read events in one task and
    /// send notifications from another. Similar to
    /// `TcpStream::into_split()`.
    pub fn split(self) -> (tokio::sync::mpsc::Receiver<CharacteristicEvent>, Notifier, String) {
        (
            self.events,
            Notifier {
                handle: self.notify_handle,
            },
            self.central_id,
        )
    }
}

/// Handle for sending notifications and indications to a central.
///
/// Obtained by calling [`Connection::split()`]. Safe to move into
/// a different task from the event receiver.
pub struct Notifier {
    handle: NotifyHandle,
}

impl Notifier {
    /// Send a notification on a characteristic.
    pub fn notify(&self, characteristic: Uuid, data: &[u8]) -> crate::Result<()> {
        self.handle.send(characteristic, data, false)
    }

    /// Send an indication on a characteristic.
    pub fn indicate(&self, characteristic: Uuid, data: &[u8]) -> crate::Result<()> {
        self.handle.send(characteristic, data, true)
    }
}

/// Internal handle for sending notifications through the FFI bridge.
pub(crate) struct NotifyHandle {
    pub(crate) sender: tokio::sync::mpsc::UnboundedSender<NotifyRequest>,
}

impl NotifyHandle {
    pub(crate) fn send(
        &self,
        characteristic: Uuid,
        data: &[u8],
        indicate: bool,
    ) -> crate::Result<()> {
        self.sender
            .send(NotifyRequest {
                characteristic,
                data: Bytes::copy_from_slice(data),
                indicate,
            })
            .map_err(|_| crate::Error::Closed)
    }
}

/// Internal request to send a notification or indication.
pub(crate) struct NotifyRequest {
    pub(crate) characteristic: Uuid,
    pub(crate) data: Bytes,
    /// Whether this is an indication (true) vs notification (false).
    /// Reserved for future use when `abp_indicate` is added to the FFI.
    #[allow(dead_code)]
    pub(crate) indicate: bool,
}
