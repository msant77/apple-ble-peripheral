# apple-ble-peripheral

BLE peripheral mode for Apple platforms (macOS/iOS) via CoreBluetooth Swift bridge.

## Architecture

```
Rust (public API)  →  C FFI  →  Swift (@_cdecl)  →  CBPeripheralManager
     ↑                               ↓
  tokio channels  ←  C callbacks  ←  delegate methods
```

- `src/peripheral.rs` — main `Peripheral` struct, async API
- `src/ffi.rs` — extern "C" declarations matching Swift exports
- `src/types.rs` — public types (ServiceDefinition, Connection, Properties)
- `src/error.rs` — error enum
- `swift/AppleBlePeripheral.swift` — CBPeripheralManager wrapper, @_cdecl exports
- `build.rs` — compiles Swift into static library via `swiftc`

## Commands

```sh
cargo build
cargo clippy -- -D warnings
cargo test
```

## Rules

- All `@_cdecl` parameters must be C-compatible primitives (no Swift structs)
- Use parallel arrays instead of struct arrays across FFI boundary
- Never hold `parking_lot::MutexGuard` across `.await` — use `tokio::sync::Mutex`
- Keep the public API generic — not tied to any specific GATT service layout
- This crate is dual-licensed MIT OR Apache-2.0

## Integration points

- **offline-studio**: `BlePeripheral` trait in `ost-network-ble/src/platform/mod.rs`
- **whisper-db**: via offline-studio, replaces the `macos_stub.rs` with a real implementation
