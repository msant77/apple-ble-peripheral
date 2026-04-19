// apple-ble-peripheral — Swift bridge to CBPeripheralManager
//
// This file is compiled by build.rs into a static library and linked
// into the Rust crate. All public functions use @_cdecl for C ABI
// compatibility. All parameters use C-compatible types only.

import CoreBluetooth
import Foundation

// MARK: - Callback type aliases (C-compatible)

typealias StateChangeFn = @convention(c) (
    UnsafeMutableRawPointer, Int32
) -> Void

typealias WriteFn = @convention(c) (
    UnsafeMutableRawPointer,
    UnsafePointer<CChar>,
    UnsafePointer<UInt8>,
    Int32,
    UnsafePointer<CChar>
) -> Void

typealias SubscribeFn = @convention(c) (
    UnsafeMutableRawPointer,
    UnsafePointer<CChar>,
    UnsafePointer<CChar>
) -> Void

typealias ReadyToUpdateFn = @convention(c) (
    UnsafeMutableRawPointer
) -> Void

// MARK: - PeripheralBridge

/// Wraps CBPeripheralManager and dispatches events to Rust via callbacks.
class PeripheralBridge: NSObject, CBPeripheralManagerDelegate {
    let manager: CBPeripheralManager
    let rustContext: UnsafeMutableRawPointer

    // Individual callback function pointers.
    let onStateChange: StateChangeFn
    let onWrite: WriteFn
    let onSubscribe: SubscribeFn
    let onUnsubscribe: SubscribeFn
    let onReadyToUpdate: ReadyToUpdateFn

    /// Registered characteristics keyed by UUID string (uppercased).
    var characteristics: [String: CBMutableCharacteristic] = [:]

    /// Centrals subscribed to each characteristic.
    var subscribers: [String: [CBCentral]] = [:]

    /// Services waiting to be added (queued until powered on).
    var pendingServices: [CBMutableService] = []

    init(
        rustContext: UnsafeMutableRawPointer,
        onStateChange: @escaping StateChangeFn,
        onWrite: @escaping WriteFn,
        onSubscribe: @escaping SubscribeFn,
        onUnsubscribe: @escaping SubscribeFn,
        onReadyToUpdate: @escaping ReadyToUpdateFn
    ) {
        self.rustContext = rustContext
        self.onStateChange = onStateChange
        self.onWrite = onWrite
        self.onSubscribe = onSubscribe
        self.onUnsubscribe = onUnsubscribe
        self.onReadyToUpdate = onReadyToUpdate
        self.manager = CBPeripheralManager(delegate: nil, queue: nil)
        super.init()
        self.manager.delegate = self
    }

    // MARK: CBPeripheralManagerDelegate

    func peripheralManagerDidUpdateState(_ peripheral: CBPeripheralManager) {
        let state = Int32(peripheral.state.rawValue)
        onStateChange(rustContext, state)

        // Add any pending services now that we're powered on.
        if peripheral.state == .poweredOn {
            for service in pendingServices {
                manager.add(service)
            }
            pendingServices.removeAll()
        }
    }

    func peripheralManager(
        _ peripheral: CBPeripheralManager,
        didAdd service: CBService,
        error: Error?
    ) {
        if let error = error {
            NSLog("[apple-ble-peripheral] Failed to add service: \(error)")
        }
    }

    func peripheralManagerDidStartAdvertising(
        _ peripheral: CBPeripheralManager,
        error: Error?
    ) {
        if let error = error {
            NSLog("[apple-ble-peripheral] Advertising failed: \(error)")
        }
    }

    func peripheralManager(
        _ peripheral: CBPeripheralManager,
        didReceiveWrite requests: [CBATTRequest]
    ) {
        for request in requests {
            let charUUID = request.characteristic.uuid.uuidString
            let data = request.value ?? Data()
            let centralID = request.central.identifier.uuidString

            charUUID.withCString { charPtr in
                centralID.withCString { centralPtr in
                    if data.isEmpty {
                        // Send a valid pointer even for empty data.
                        var zero: UInt8 = 0
                        onWrite(rustContext, charPtr, &zero, 0, centralPtr)
                    } else {
                        data.withUnsafeBytes { rawBuf in
                            let ptr = rawBuf.baseAddress!.assumingMemoryBound(to: UInt8.self)
                            onWrite(
                                rustContext, charPtr, ptr, Int32(data.count), centralPtr
                            )
                        }
                    }
                }
            }

            // Respond to the write request.
            manager.respond(to: request, withResult: .success)
        }
    }

    func peripheralManager(
        _ peripheral: CBPeripheralManager,
        central: CBCentral,
        didSubscribeTo characteristic: CBCharacteristic
    ) {
        let charUUID = characteristic.uuid.uuidString
        let centralID = central.identifier.uuidString

        // Track subscriber.
        subscribers[charUUID, default: []].append(central)

        charUUID.withCString { charPtr in
            centralID.withCString { centralPtr in
                onSubscribe(rustContext, charPtr, centralPtr)
            }
        }
    }

    func peripheralManager(
        _ peripheral: CBPeripheralManager,
        central: CBCentral,
        didUnsubscribeFrom characteristic: CBCharacteristic
    ) {
        let charUUID = characteristic.uuid.uuidString
        let centralID = central.identifier.uuidString

        // Remove subscriber.
        subscribers[charUUID]?.removeAll { $0.identifier == central.identifier }

        charUUID.withCString { charPtr in
            centralID.withCString { centralPtr in
                onUnsubscribe(rustContext, charPtr, centralPtr)
            }
        }
    }

    func peripheralManagerIsReady(toUpdateSubscribers peripheral: CBPeripheralManager) {
        onReadyToUpdate(rustContext)
    }

    // MARK: Service management

    func addService(uuid: String, primary: Bool, charUUIDs: [String], charProps: [UInt8]) {
        let serviceUUID = CBUUID(string: uuid)
        let service = CBMutableService(type: serviceUUID, primary: primary)

        var cbChars: [CBMutableCharacteristic] = []
        for i in 0..<charUUIDs.count {
            let cbuuid = CBUUID(string: charUUIDs[i])
            let properties = CBCharacteristicProperties(rawValue: UInt(charProps[i]))

            // Determine permissions from properties.
            var permissions: CBAttributePermissions = []
            if properties.contains(.read) { permissions.insert(.readable) }
            if properties.contains(.write) || properties.contains(.writeWithoutResponse) {
                permissions.insert(.writeable)
            }

            let characteristic = CBMutableCharacteristic(
                type: cbuuid,
                properties: properties,
                value: nil,
                permissions: permissions
            )
            cbChars.append(characteristic)
            characteristics[charUUIDs[i].uppercased()] = characteristic
        }

        service.characteristics = cbChars

        if manager.state == .poweredOn {
            manager.add(service)
        } else {
            pendingServices.append(service)
        }
    }

    // MARK: Advertising

    func startAdvertising(serviceUUIDs: [String], localName: String?) {
        var advertisementData: [String: Any] = [:]

        if !serviceUUIDs.isEmpty {
            advertisementData[CBAdvertisementDataServiceUUIDsKey] =
                serviceUUIDs.map { CBUUID(string: $0) }
        }
        if let name = localName {
            advertisementData[CBAdvertisementDataLocalNameKey] = name
        }

        manager.startAdvertising(advertisementData)
    }

    func stopAdvertising() {
        manager.stopAdvertising()
    }

    // MARK: Notifications

    func sendNotification(charUUID: String, data: Data) -> Bool {
        guard let characteristic = characteristics[charUUID.uppercased()] else {
            return false
        }
        return manager.updateValue(data, for: characteristic, onSubscribedCentrals: nil)
    }
}

// MARK: - Global bridge storage

/// All active bridges, keyed by opaque pointer.
private var bridges: [UnsafeMutableRawPointer: PeripheralBridge] = [:]
private let bridgesLock = NSLock()

// MARK: - C API

@_cdecl("abp_create")
func abp_create(
    rustContext: UnsafeMutableRawPointer,
    onStateChange: @escaping StateChangeFn,
    onWrite: @escaping WriteFn,
    onSubscribe: @escaping SubscribeFn,
    onUnsubscribe: @escaping SubscribeFn,
    onReadyToUpdate: @escaping ReadyToUpdateFn
) -> UnsafeMutableRawPointer {
    let bridge = PeripheralBridge(
        rustContext: rustContext,
        onStateChange: onStateChange,
        onWrite: onWrite,
        onSubscribe: onSubscribe,
        onUnsubscribe: onUnsubscribe,
        onReadyToUpdate: onReadyToUpdate
    )
    let ptr = Unmanaged.passRetained(bridge).toOpaque()
    bridgesLock.lock()
    bridges[ptr] = bridge
    bridgesLock.unlock()
    return ptr
}

@_cdecl("abp_destroy")
func abp_destroy(handle: UnsafeMutableRawPointer) {
    bridgesLock.lock()
    if let bridge = bridges.removeValue(forKey: handle) {
        bridge.stopAdvertising()
    }
    bridgesLock.unlock()
    Unmanaged<PeripheralBridge>.fromOpaque(handle).release()
}

@_cdecl("abp_add_service")
func abp_add_service(
    handle: UnsafeMutableRawPointer,
    serviceUUID: UnsafePointer<CChar>,
    primary: Int32,
    charUUIDs: UnsafePointer<UnsafePointer<CChar>>,
    charProps: UnsafePointer<UInt8>,
    charCount: Int32
) -> Int32 {
    guard let bridge = getBridge(handle) else { return -1 }

    let uuid = String(cString: serviceUUID)
    var uuids: [String] = []
    var props: [UInt8] = []
    for i in 0..<Int(charCount) {
        uuids.append(String(cString: charUUIDs[i]))
        props.append(charProps[i])
    }

    bridge.addService(uuid: uuid, primary: primary != 0, charUUIDs: uuids, charProps: props)
    return 0
}

@_cdecl("abp_start_advertising")
func abp_start_advertising(
    handle: UnsafeMutableRawPointer,
    serviceUUIDs: UnsafePointer<UnsafePointer<CChar>>,
    uuidCount: Int32,
    localName: UnsafePointer<CChar>?
) -> Int32 {
    guard let bridge = getBridge(handle) else { return -1 }

    var uuids: [String] = []
    for i in 0..<Int(uuidCount) {
        uuids.append(String(cString: serviceUUIDs[i]))
    }

    let name = localName.map { String(cString: $0) }
    bridge.startAdvertising(serviceUUIDs: uuids, localName: name)
    return 0
}

@_cdecl("abp_stop_advertising")
func abp_stop_advertising(handle: UnsafeMutableRawPointer) -> Int32 {
    guard let bridge = getBridge(handle) else { return -1 }
    bridge.stopAdvertising()
    return 0
}

@_cdecl("abp_is_advertising")
func abp_is_advertising(handle: UnsafeMutableRawPointer) -> Int32 {
    guard let bridge = getBridge(handle) else { return 0 }
    return bridge.manager.isAdvertising ? 1 : 0
}

@_cdecl("abp_notify")
func abp_notify(
    handle: UnsafeMutableRawPointer,
    charUUID: UnsafePointer<CChar>,
    data: UnsafePointer<UInt8>,
    dataLen: Int32
) -> Int32 {
    guard let bridge = getBridge(handle) else { return -2 }
    let uuid = String(cString: charUUID)
    let bytes = Data(bytes: data, count: Int(dataLen))
    return bridge.sendNotification(charUUID: uuid, data: bytes) ? 0 : -1
}

@_cdecl("abp_state")
func abp_state(handle: UnsafeMutableRawPointer) -> Int32 {
    guard let bridge = getBridge(handle) else { return 0 }
    return Int32(bridge.manager.state.rawValue)
}

// MARK: - Helpers

private func getBridge(_ handle: UnsafeMutableRawPointer) -> PeripheralBridge? {
    bridgesLock.lock()
    defer { bridgesLock.unlock() }
    return bridges[handle]
}
