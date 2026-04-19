//! The main `Peripheral` struct — wraps `CBPeripheralManager` via FFI.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::Arc;

/// Send-safe wrapper for the opaque FFI handle.
///
/// The pointer is only dereferenced by Swift on its dispatch queue,
/// which synchronizes access. Rust never dereferences it.
#[derive(Clone, Copy)]
struct FfiHandle(*mut c_void);
unsafe impl Send for FfiHandle {}
unsafe impl Sync for FfiHandle {}

use bytes::Bytes;
use parking_lot::Mutex;
use tokio::sync::{mpsc, watch};
use tracing::{debug, info};
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::ffi;
use crate::types::{
    AdvertisementConfig, CharacteristicEvent, Connection, NotifyHandle, NotifyRequest,
    ServiceDefinition,
};

/// CBManagerState values from CoreBluetooth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ManagerState {
    Unknown = 0,
    Resetting = 1,
    Unsupported = 2,
    Unauthorized = 3,
    PoweredOff = 4,
    PoweredOn = 5,
}

impl From<i32> for ManagerState {
    fn from(v: i32) -> Self {
        match v {
            0 => ManagerState::Unknown,
            1 => ManagerState::Resetting,
            2 => ManagerState::Unsupported,
            3 => ManagerState::Unauthorized,
            4 => ManagerState::PoweredOff,
            5 => ManagerState::PoweredOn,
            _ => ManagerState::Unknown,
        }
    }
}

/// Shared context passed to Swift callbacks.
///
/// Stored as a raw pointer — must outlive the peripheral manager.
struct CallbackContext {
    /// Channel for write events from centrals.
    write_tx: mpsc::UnboundedSender<CharacteristicEvent>,
    /// Channel for subscribe events (central_id).
    subscribe_tx: mpsc::UnboundedSender<(Uuid, String)>,
    /// Channel for unsubscribe events.
    _unsubscribe_tx: mpsc::UnboundedSender<(Uuid, String)>,
    /// Watch channel for manager state changes.
    state_tx: watch::Sender<ManagerState>,
    /// Signal that the peripheral is ready to send more notifications.
    /// Shared with the notify consumer task so it can resume after backpressure.
    ready_tx: Arc<tokio::sync::Notify>,
}

/// BLE peripheral for Apple platforms.
///
/// Wraps `CBPeripheralManager` via a Swift bridge. Supports macOS and iOS.
///
/// # Example
///
/// ```rust,no_run
/// use apple_ble_peripheral::*;
/// use uuid::Uuid;
///
/// # async fn example() -> Result<()> {
/// let peripheral = Peripheral::new()?;
///
/// let service_uuid = Uuid::parse_str("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0").unwrap();
/// let write_uuid = Uuid::parse_str("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f1").unwrap();
/// let read_uuid = Uuid::parse_str("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f2").unwrap();
///
/// // Register a GATT service
/// let service = ServiceDefinition::new(service_uuid)
///     .characteristic(write_uuid, Properties::WRITE | Properties::WRITE_WITHOUT_RESPONSE)
///     .characteristic(read_uuid, Properties::READ | Properties::NOTIFY);
///
/// peripheral.add_service(service).await?;
///
/// // Start advertising
/// peripheral.start_advertising(AdvertisementConfig {
///     local_name: Some("My Device".into()),
///     service_uuids: vec![service_uuid],
/// }).await?;
///
/// // Wait for a connection
/// let mut conn = peripheral.accept().await?;
/// while let Some(event) = conn.events.recv().await {
///     conn.notify(read_uuid, &event.data)?;
/// }
/// # Ok(())
/// # }
/// ```
pub struct Peripheral {
    /// Opaque handle to the Swift PeripheralBridge.
    handle: *mut c_void,
    /// Prevent the callback context from being dropped while Swift holds it.
    _context: *mut CallbackContext,
    /// Receive write events from centrals.
    write_rx: Arc<Mutex<mpsc::UnboundedReceiver<CharacteristicEvent>>>,
    /// Receive subscribe events.
    subscribe_rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<(Uuid, String)>>>,
    /// Watch the manager state.
    state_rx: watch::Receiver<ManagerState>,
    /// Kept alive for the notify consumer task (shared with CallbackContext).
    _ready_notify: Arc<tokio::sync::Notify>,
    /// Channel for outgoing notifications (fed by Connection handles).
    notify_tx: mpsc::UnboundedSender<NotifyRequest>,
    /// Kept alive for the notify consumer task.
    _notify_rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<NotifyRequest>>>,
}

// The raw pointers are only accessed from the thread that created them
// or from C callbacks which are synchronized by CoreBluetooth's dispatch queue.
unsafe impl Send for Peripheral {}
unsafe impl Sync for Peripheral {}

impl Peripheral {
    /// Create a new BLE peripheral manager.
    ///
    /// Initializes `CBPeripheralManager` under the hood. The manager
    /// starts in an unknown state — wait for `PoweredOn` before
    /// registering services or advertising.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub fn new() -> Result<Self> {
        let (write_tx, write_rx) = mpsc::unbounded_channel();
        let (subscribe_tx, subscribe_rx) = mpsc::unbounded_channel();
        let (unsubscribe_tx, _unsubscribe_rx) = mpsc::unbounded_channel();
        let (state_tx, state_rx) = watch::channel(ManagerState::Unknown);
        let ready_notify = Arc::new(tokio::sync::Notify::new());
        let (notify_tx, notify_rx) = mpsc::unbounded_channel::<NotifyRequest>();

        let context = Box::new(CallbackContext {
            write_tx,
            subscribe_tx,
            _unsubscribe_tx: unsubscribe_tx,
            state_tx,
            ready_tx: ready_notify.clone(),
        });
        let context_ptr = Box::into_raw(context);

        let handle = unsafe {
            ffi::abp_create(
                context_ptr as *mut c_void,
                cb_state_change,
                cb_write,
                cb_subscribe,
                cb_unsubscribe,
                cb_ready_to_update,
            )
        };

        if handle.is_null() {
            // Drop the context since Swift won't hold it.
            unsafe { drop(Box::from_raw(context_ptr)) };
            return Err(Error::Ffi("abp_create returned null".into()));
        }

        info!("Apple BLE peripheral created");

        // Spawn the notify consumer — reads NotifyRequests and calls
        // abp_notify() via FFI to send data to connected centrals.
        let ffi_handle = FfiHandle(handle);
        let notify_ready = Arc::new(tokio::sync::Notify::new());
        let notify_ready_consumer = notify_ready.clone();
        let notify_rx_consumer = Arc::new(tokio::sync::Mutex::new(notify_rx));
        let notify_rx_ref = notify_rx_consumer.clone();

        // Spawn the consumer if a tokio runtime is available.
        // In unit tests without a runtime, the consumer is not needed.
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(notify_consumer_loop(
                ffi_handle,
                notify_rx_ref,
                notify_ready_consumer,
            ));
        }

        Ok(Self {
            handle,
            _context: context_ptr,
            write_rx: Arc::new(Mutex::new(write_rx)),
            subscribe_rx: Arc::new(tokio::sync::Mutex::new(subscribe_rx)),
            state_rx,
            _ready_notify: notify_ready,
            notify_tx,
            _notify_rx: notify_rx_consumer,
        })
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub fn new() -> Result<Self> {
        Err(Error::PlatformNotSupported)
    }

    /// Current `CBPeripheralManager` state.
    pub fn state(&self) -> ManagerState {
        *self.state_rx.borrow()
    }

    /// Wait until the manager reaches `PoweredOn`.
    pub async fn wait_for_power_on(&mut self) -> Result<()> {
        loop {
            let state = *self.state_rx.borrow_and_update();
            match state {
                ManagerState::PoweredOn => return Ok(()),
                ManagerState::Unsupported => {
                    return Err(Error::InvalidState("BLE not supported".into()))
                }
                ManagerState::Unauthorized => {
                    return Err(Error::InvalidState("Bluetooth unauthorized".into()))
                }
                _ => {}
            }
            self.state_rx
                .changed()
                .await
                .map_err(|_| Error::Closed)?;
        }
    }

    /// Register a GATT service.
    ///
    /// The peripheral manager must be powered on. Call
    /// [`wait_for_power_on`](Self::wait_for_power_on) first.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub async fn add_service(&self, service: ServiceDefinition) -> Result<()> {
        let service_uuid =
            CString::new(service.uuid.to_string()).map_err(|e| Error::Ffi(e.to_string()))?;

        // Build parallel arrays for characteristic UUIDs and properties.
        let char_uuid_cstrings: Vec<CString> = service
            .characteristics
            .iter()
            .map(|c| CString::new(c.uuid.to_string()).unwrap())
            .collect();
        let char_uuid_ptrs: Vec<*const c_char> =
            char_uuid_cstrings.iter().map(|s| s.as_ptr()).collect();
        let char_props: Vec<u8> = service
            .characteristics
            .iter()
            .map(|c| c.properties.bits())
            .collect();

        let rc = unsafe {
            ffi::abp_add_service(
                self.handle,
                service_uuid.as_ptr(),
                if service.primary { 1 } else { 0 },
                char_uuid_ptrs.as_ptr(),
                char_props.as_ptr(),
                char_uuid_ptrs.len() as c_int,
            )
        };

        if rc < 0 {
            return Err(Error::ServiceRegistration(format!("abp_add_service returned {rc}")));
        }

        debug!("GATT service registered: {}", service.uuid);
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub async fn add_service(&self, _service: ServiceDefinition) -> Result<()> {
        Err(Error::PlatformNotSupported)
    }

    /// Start BLE advertising.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub async fn start_advertising(&self, config: AdvertisementConfig) -> Result<()> {
        let uuid_cstrings: Vec<CString> = config
            .service_uuids
            .iter()
            .map(|u| CString::new(u.to_string()).unwrap())
            .collect();
        let uuid_ptrs: Vec<*const c_char> = uuid_cstrings.iter().map(|s| s.as_ptr()).collect();

        let local_name = config
            .local_name
            .as_ref()
            .map(|n| CString::new(n.as_str()).unwrap());
        let name_ptr = local_name
            .as_ref()
            .map(|n| n.as_ptr())
            .unwrap_or(std::ptr::null());

        let rc = unsafe {
            ffi::abp_start_advertising(
                self.handle,
                uuid_ptrs.as_ptr(),
                uuid_ptrs.len() as c_int,
                name_ptr,
            )
        };

        if rc < 0 {
            return Err(Error::Advertising(format!(
                "abp_start_advertising returned {rc}"
            )));
        }

        info!("BLE advertising started");
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub async fn start_advertising(&self, _config: AdvertisementConfig) -> Result<()> {
        Err(Error::PlatformNotSupported)
    }

    /// Stop BLE advertising.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub async fn stop_advertising(&self) -> Result<()> {
        unsafe { ffi::abp_stop_advertising(self.handle) };
        info!("BLE advertising stopped");
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub async fn stop_advertising(&self) -> Result<()> {
        Err(Error::PlatformNotSupported)
    }

    /// Whether the peripheral is currently advertising.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub fn is_advertising(&self) -> bool {
        unsafe { ffi::abp_is_advertising(self.handle) == 1 }
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub fn is_advertising(&self) -> bool {
        false
    }

    /// Wait for an incoming connection from a central.
    ///
    /// Returns a [`Connection`] when a central subscribes to any
    /// characteristic on this peripheral.
    pub async fn accept(&self) -> Result<Connection> {
        let (char_uuid, central_id) = self
            .subscribe_rx
            .lock()
            .await
            .recv()
            .await
            .ok_or(Error::Closed)?;

        debug!("Central connected: {central_id} (subscribed to {char_uuid})");

        // Create a filtered channel for this central's write events.
        let (event_tx, event_rx) = mpsc::channel(64);
        let central_id_clone = central_id.clone();
        // Spawn a task that filters write events for this central.
        // Use a tokio Mutex to allow holding it across .await.
        let write_rx_tokio = Arc::new(tokio::sync::Mutex::new(
            std::mem::replace(&mut *self.write_rx.lock(), mpsc::unbounded_channel().1),
        ));
        // Move the original receiver into the tokio Mutex.
        // This task owns it now — only one accept() at a time is supported.
        tokio::spawn(async move {
            loop {
                let event = write_rx_tokio.lock().await.recv().await;
                match event {
                    Some(e) if e.central_id == central_id_clone => {
                        if event_tx.send(e).await.is_err() {
                            break;
                        }
                    }
                    Some(_) => {
                        // Event for a different central — in a real
                        // implementation we'd route this properly.
                    }
                    None => break,
                }
            }
        });

        Ok(Connection {
            events: event_rx,
            central_id,
            notify_handle: NotifyHandle {
                sender: self.notify_tx.clone(),
            },
        })
    }
}

impl Drop for Peripheral {
    fn drop(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            unsafe { ffi::abp_destroy(self.handle) };
            // Reclaim the callback context.
            unsafe { drop(Box::from_raw(self._context)) };
        }
    }
}

// ── Notify consumer ─────────────────────────────────────────────────

/// Background task that reads `NotifyRequest`s and calls `abp_notify`
/// via FFI to push data to connected centrals.
async fn notify_consumer_loop(
    handle: FfiHandle,
    rx: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<NotifyRequest>>>,
    ready: Arc<tokio::sync::Notify>,
) {
    loop {
        let request = rx.lock().await.recv().await;
        let Some(req) = request else { break };

        let Ok(char_uuid) = CString::new(req.characteristic.to_string()) else {
            continue;
        };

        loop {
            let rc = unsafe {
                ffi::abp_notify(
                    handle.0,
                    char_uuid.as_ptr(),
                    req.data.as_ptr(),
                    req.data.len() as c_int,
                )
            };
            match rc {
                0 => break,
                -1 => {
                    // Queue full — wait for CoreBluetooth ready signal.
                    ready.notified().await;
                }
                _ => {
                    debug!("abp_notify failed: {rc}");
                    break;
                }
            }
        }
    }
}

// ── C callbacks ─────────────────────────────────────────────────────
//
// These are called from Swift on CoreBluetooth's dispatch queue.
// They push data into tokio channels for the async Rust side.

extern "C" fn cb_state_change(ctx: *mut c_void, state: c_int) {
    let context = unsafe { &*(ctx as *const CallbackContext) };
    let new_state = ManagerState::from(state);
    debug!("CBPeripheralManager state → {new_state:?}");
    let _ = context.state_tx.send(new_state);
}

extern "C" fn cb_write(
    ctx: *mut c_void,
    char_uuid: *const c_char,
    data: *const u8,
    data_len: c_int,
    central_id: *const c_char,
) {
    let context = unsafe { &*(ctx as *const CallbackContext) };

    let uuid_str = unsafe { CStr::from_ptr(char_uuid) }
        .to_str()
        .unwrap_or("");
    let uuid = Uuid::parse_str(uuid_str).unwrap_or(Uuid::nil());
    let bytes = unsafe { std::slice::from_raw_parts(data, data_len as usize) };
    let central = unsafe { CStr::from_ptr(central_id) }
        .to_str()
        .unwrap_or("")
        .to_string();

    let _ = context.write_tx.send(CharacteristicEvent {
        characteristic_uuid: uuid,
        data: Bytes::copy_from_slice(bytes),
        central_id: central,
    });
}

extern "C" fn cb_subscribe(ctx: *mut c_void, char_uuid: *const c_char, central_id: *const c_char) {
    let context = unsafe { &*(ctx as *const CallbackContext) };

    let uuid_str = unsafe { CStr::from_ptr(char_uuid) }
        .to_str()
        .unwrap_or("");
    let uuid = Uuid::parse_str(uuid_str).unwrap_or(Uuid::nil());
    let central = unsafe { CStr::from_ptr(central_id) }
        .to_str()
        .unwrap_or("")
        .to_string();

    info!("Central {central} subscribed to {uuid}");
    let _ = context.subscribe_tx.send((uuid, central));
}

extern "C" fn cb_unsubscribe(
    ctx: *mut c_void,
    char_uuid: *const c_char,
    central_id: *const c_char,
) {
    let context = unsafe { &*(ctx as *const CallbackContext) };

    let uuid_str = unsafe { CStr::from_ptr(char_uuid) }
        .to_str()
        .unwrap_or("");
    let central = unsafe { CStr::from_ptr(central_id) }
        .to_str()
        .unwrap_or("")
        .to_string();

    debug!("Central {central} unsubscribed from {uuid_str}");
    let _ = context._unsubscribe_tx.send((
        Uuid::parse_str(uuid_str).unwrap_or(Uuid::nil()),
        central,
    ));
}

extern "C" fn cb_ready_to_update(ctx: *mut c_void) {
    let context = unsafe { &*(ctx as *const CallbackContext) };
    context.ready_tx.notify_one();
}
