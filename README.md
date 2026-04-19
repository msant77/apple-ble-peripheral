# apple-ble-peripheral

**BLE peripheral mode for Apple platforms (macOS/iOS) via CoreBluetooth.**

[![Crates.io](https://img.shields.io/crates/v/apple-ble-peripheral.svg)](https://crates.io/crates/apple-ble-peripheral)
[![License](https://img.shields.io/crates/l/apple-ble-peripheral.svg)](LICENSE-MIT)

## Why?

Popular Rust BLE libraries like [btleplug](https://crates.io/crates/btleplug) only support **central** mode on Apple platforms — they can scan for and connect to peripherals, but cannot **be** a peripheral. This means a Mac or iPhone can discover other devices but can't be discovered by them.

`apple-ble-peripheral` bridges this gap by wrapping CoreBluetooth's `CBPeripheralManager` via a Swift FFI layer, giving you full peripheral capabilities:

- **Register GATT services** with custom characteristics
- **Advertise** as a BLE peripheral
- **Accept connections** from central devices
- **Receive writes** from connected centrals
- **Send notifications and indications** back to centrals

## Platform support

| Platform | Status |
|----------|--------|
| macOS 12+ | Supported |
| iOS 14+ | Supported |
| Linux | Use [bluer](https://crates.io/crates/bluer) instead |
| Windows | Use [windows](https://crates.io/crates/windows) crate instead |

## Requirements

- **Xcode** (or Swift toolchain) installed — `swiftc` must be in PATH
- **Bluetooth entitlement** in your app's entitlements:
  ```xml
  <key>com.apple.security.device.bluetooth</key>
  <true/>
  ```
- **Usage description** in Info.plist:
  ```xml
  <key>NSBluetoothAlwaysUsageDescription</key>
  <string>This app uses Bluetooth to communicate with nearby devices.</string>
  ```

## Quick start

```rust,no_run
use apple_ble_peripheral::*;
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<()> {
    let mut peripheral = Peripheral::new()?;
    peripheral.wait_for_power_on().await?;

    let svc_uuid = Uuid::parse_str("12345678-1234-1234-1234-123456789abc").unwrap();
    let write_uuid = Uuid::parse_str("12345678-1234-1234-1234-123456789abd").unwrap();
    let read_uuid = Uuid::parse_str("12345678-1234-1234-1234-123456789abe").unwrap();

    // Register a GATT service with two characteristics
    peripheral.add_service(
        ServiceDefinition::new(svc_uuid)
            .characteristic(write_uuid, Properties::WRITE | Properties::WRITE_WITHOUT_RESPONSE)
            .characteristic(read_uuid, Properties::READ | Properties::NOTIFY),
    ).await?;

    // Start advertising
    peripheral.start_advertising(AdvertisementConfig {
        local_name: Some("My Rust Device".into()),
        service_uuids: vec![svc_uuid],
    }).await?;

    println!("Advertising... waiting for a central to connect");

    // Accept a connection
    let mut conn = peripheral.accept().await?;
    println!("Central connected: {}", conn.central_id);

    // Echo writes back as notifications
    while let Some(event) = conn.events.recv().await {
        println!("Received {} bytes on {}", event.data.len(), event.characteristic_uuid);
        conn.notify(read_uuid, &event.data)?;
    }

    Ok(())
}
```

## How it works

```
┌─────────────────────────────────────────────┐
│              Your Rust code                  │
│                                              │
│  Peripheral::new() → add_service() →        │
│  start_advertising() → accept() → ...       │
├──────────────────┬──────────────────────────┤
│   src/ffi.rs     │  extern "C" declarations │
├──────────────────┼──────────────────────────┤
│   Swift bridge   │  @_cdecl C exports       │
│                  │  CBPeripheralManager      │
│                  │  CBPeripheralManagerDlg   │
├──────────────────┴──────────────────────────┤
│           CoreBluetooth framework            │
└─────────────────────────────────────────────┘
```

1. `build.rs` compiles `swift/AppleBlePeripheral.swift` into a static library using `swiftc`
2. Rust links against the static library + CoreBluetooth framework
3. Rust calls into Swift via `@_cdecl` C-compatible functions
4. Swift calls back into Rust via C function pointers when events occur (writes, subscriptions, state changes)
5. Events are dispatched into tokio channels for async consumption

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.
