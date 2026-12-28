//! Gives `hidl` the version that it prints, and `hidl.exe` its name and its version as the Explorer and the Task Manager show them.
//!
//! A release of HexRS is built from three repositories, and all its programs carry the name and the version of that release. Its build sets
//! `HEXRS_VERSION` once for all of them. Without it this is HIDL, with the version of this package.

use winresource::{VersionInfo, WindowsResource};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=HEXRS_VERSION");
    let set = |name: &str| std::env::var(name).unwrap_or_default();
    let release = set("HEXRS_VERSION");
    let version = if release.is_empty() { set("CARGO_PKG_VERSION") } else { release.clone() };
    println!("cargo:rustc-env=HIDL_VERSION={version}");
    if set("CARGO_CFG_TARGET_OS") != "windows" || set("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let mut resource = WindowsResource::new();
    resource
        .set("ProductName", "HIDL")
        .set("FileDescription", "HIDL")
        .set("LegalCopyright", "MIT license")
        .set("OriginalFilename", "hidl.exe");
    if !release.is_empty() {
        resource
            .set("ProductName", "HexRS")
            .set("ProductVersion", &release)
            .set_version_info(VersionInfo::PRODUCTVERSION, number(&release));
    }
    if let Err(error) = resource.compile_for("hidl") {
        assert!(
            release.is_empty(),
            "hidl.exe has no version, the resource compiler of the Windows SDK didn't run: {error}"
        );
        println!(
            "cargo:warning=hidl.exe has no version, because the resource compiler of the Windows SDK didn't run: {error}"
        );
    }
}

/// A version such as 5.0.1 as Windows keeps it, with 16 bits for each part.
fn number(version: &str) -> u64 {
    let parts = version.split(['.', '-', '+']).chain(["0"; 3]).take(3);
    parts.fold(0, |number, part| {
        (number << 16) | u64::from(part.parse::<u16>().unwrap_or(0))
    }) << 16
}
