//! Simple example: advertise as a BLE peripheral and echo writes back.
//!
//! Run with: `cargo run --example advertise`

use apple_ble_peripheral::*;
use uuid::Uuid;

const SERVICE_UUID: &str = "12345678-1234-1234-1234-123456789abc";
const WRITE_UUID: &str = "12345678-1234-1234-1234-123456789abd";
const READ_UUID: &str = "12345678-1234-1234-1234-123456789abe";

#[tokio::main]
async fn main() -> Result<()> {
    // Create the peripheral manager.
    let mut peripheral = Peripheral::new()?;
    println!("Waiting for Bluetooth to power on...");
    peripheral.wait_for_power_on().await?;
    println!("Bluetooth is ready.");

    let svc_uuid = Uuid::parse_str(SERVICE_UUID).unwrap();
    let write_uuid = Uuid::parse_str(WRITE_UUID).unwrap();
    let read_uuid = Uuid::parse_str(READ_UUID).unwrap();

    // Register GATT service.
    peripheral
        .add_service(
            ServiceDefinition::new(svc_uuid)
                .characteristic(
                    write_uuid,
                    Properties::WRITE | Properties::WRITE_WITHOUT_RESPONSE,
                )
                .characteristic(read_uuid, Properties::READ | Properties::NOTIFY),
        )
        .await?;
    println!("GATT service registered.");

    // Start advertising.
    peripheral
        .start_advertising(AdvertisementConfig {
            local_name: Some("Rust BLE Peripheral".into()),
            service_uuids: vec![svc_uuid],
        })
        .await?;
    println!("Advertising... use a BLE scanner app to find 'Rust BLE Peripheral'");

    // Wait for a central to connect.
    let mut conn = peripheral.accept().await?;
    println!("Central connected: {}", conn.central_id);

    // Echo loop: read writes and send them back as notifications.
    while let Some(event) = conn.events.recv().await {
        println!(
            "[{}] {} bytes from {}",
            event.characteristic_uuid,
            event.data.len(),
            event.central_id,
        );
        if let Err(e) = conn.notify(read_uuid, &event.data) {
            eprintln!("Notify error: {e}");
        }
    }

    println!("Central disconnected.");
    peripheral.stop_advertising().await?;

    Ok(())
}
