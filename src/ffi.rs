//! C FFI declarations for the Swift bridge.
//!
//! These functions are implemented in `swift/AppleBlePeripheral.swift`
//! and exported via `@_cdecl`. The Rust side calls them to control the
//! `CBPeripheralManager`, and Swift calls the callback function pointers
//! to deliver events back to Rust.
//!
//! All parameter types are C-compatible primitives so that `@_cdecl`
//! can export them without Objective-C bridging issues.

use std::os::raw::{c_char, c_int, c_void};

// ── Callback type aliases ───────────────────────────────────────────

/// Called when CBPeripheralManager state changes.
/// `state`: 0=unknown, 1=resetting, 2=unsupported, 3=unauthorized,
///          4=poweredOff, 5=poweredOn
pub type StateChangeFn = extern "C" fn(ctx: *mut c_void, state: c_int);

/// Called when a central writes to a characteristic.
pub type WriteFn = extern "C" fn(
    ctx: *mut c_void,
    char_uuid: *const c_char,
    data: *const u8,
    data_len: c_int,
    central_id: *const c_char,
);

/// Called when a central subscribes or unsubscribes.
pub type SubscribeFn =
    extern "C" fn(ctx: *mut c_void, char_uuid: *const c_char, central_id: *const c_char);

/// Called when the peripheral is ready to send the next notification.
pub type ReadyToUpdateFn = extern "C" fn(ctx: *mut c_void);

// ── Extern C functions (implemented in Swift) ───────────────────────

extern "C" {
    /// Create a new peripheral manager. Returns an opaque handle.
    ///
    /// Callbacks are passed as individual function pointers (not a struct)
    /// to satisfy `@_cdecl` requirements.
    pub fn abp_create(
        rust_context: *mut c_void,
        on_state_change: StateChangeFn,
        on_write: WriteFn,
        on_subscribe: SubscribeFn,
        on_unsubscribe: SubscribeFn,
        on_ready_to_update: ReadyToUpdateFn,
    ) -> *mut c_void;

    /// Destroy the peripheral manager and free resources.
    pub fn abp_destroy(handle: *mut c_void);

    /// Add a GATT service.
    ///
    /// Characteristics are passed as two parallel arrays:
    /// - `char_uuids`: array of null-terminated UUID strings
    /// - `char_props`: array of property bitmasks
    ///
    /// Returns 0 on success, negative on error.
    pub fn abp_add_service(
        handle: *mut c_void,
        service_uuid: *const c_char,
        primary: c_int,
        char_uuids: *const *const c_char,
        char_props: *const u8,
        char_count: c_int,
    ) -> c_int;

    /// Start advertising.
    /// Returns 0 on success, negative on error.
    pub fn abp_start_advertising(
        handle: *mut c_void,
        service_uuids: *const *const c_char,
        uuid_count: c_int,
        local_name: *const c_char,
    ) -> c_int;

    /// Stop advertising.
    pub fn abp_stop_advertising(handle: *mut c_void) -> c_int;

    /// Check if currently advertising. Returns 1 if yes, 0 if no.
    pub fn abp_is_advertising(handle: *mut c_void) -> c_int;

    /// Send a notification to subscribed centrals on a characteristic.
    /// Returns 0 on success, -1 if the queue is full, -2 on error.
    pub fn abp_notify(
        handle: *mut c_void,
        char_uuid: *const c_char,
        data: *const u8,
        data_len: c_int,
    ) -> c_int;

    /// Get the current CBPeripheralManager state (raw CBManagerState value).
    #[allow(dead_code)]
    pub fn abp_state(handle: *mut c_void) -> c_int;
}
