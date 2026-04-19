use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Only compile Swift on Apple targets.
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" && target_os != "ios" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

    let swift_source = manifest_dir
        .join("swift")
        .join("AppleBlePeripheral.swift");
    let lib_name = "apple_ble_swift";
    let lib_output = out_dir.join(format!("lib{lib_name}.a"));

    // Determine the target triple for cross-compilation (e.g., iOS).
    let target = env::var("TARGET").unwrap_or_default();
    let mut swiftc_args: Vec<String> = vec![
        "-emit-library".into(),
        "-static".into(),
        "-parse-as-library".into(),
        "-module-name".into(),
        "AppleBlePeripheral".into(),
        swift_source.to_string_lossy().into(),
        "-o".into(),
        lib_output.to_string_lossy().into(),
    ];

    // Map Rust target triples to Swift targets.
    if target.contains("aarch64-apple-ios") && !target.contains("sim") {
        swiftc_args.extend(["-target".into(), "arm64-apple-ios14.0".into()]);
        swiftc_args.extend(["-sdk".into(), sdk_path("iphoneos")]);
    } else if target.contains("aarch64-apple-ios-sim") {
        swiftc_args.extend(["-target".into(), "arm64-apple-ios14.0-simulator".into()]);
        swiftc_args.extend(["-sdk".into(), sdk_path("iphonesimulator")]);
    } else if target.contains("x86_64-apple-ios") {
        swiftc_args.extend([
            "-target".into(),
            "x86_64-apple-ios14.0-simulator".into(),
        ]);
        swiftc_args.extend(["-sdk".into(), sdk_path("iphonesimulator")]);
    }
    // macOS: no extra flags needed — swiftc defaults to the host.

    let status = Command::new("swiftc")
        .args(&swiftc_args)
        .status()
        .expect("Failed to run swiftc. Is Xcode or Swift installed?");

    assert!(
        status.success(),
        "Swift compilation failed. Check that CoreBluetooth is available."
    );

    // Link the compiled Swift library.
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static={lib_name}");

    // Link Apple frameworks.
    println!("cargo:rustc-link-lib=framework=CoreBluetooth");
    println!("cargo:rustc-link-lib=framework=Foundation");

    // Re-run if Swift source changes.
    println!("cargo:rerun-if-changed=swift/AppleBlePeripheral.swift");
}

/// Get the SDK path for a given platform using `xcrun`.
fn sdk_path(sdk: &str) -> String {
    let output = Command::new("xcrun")
        .args(["--sdk", sdk, "--show-sdk-path"])
        .output()
        .expect("xcrun failed — is Xcode installed?");
    String::from_utf8(output.stdout)
        .expect("invalid xcrun output")
        .trim()
        .to_string()
}
