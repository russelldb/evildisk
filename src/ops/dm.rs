//! Device-mapper operations for creating dm-delay and dm-flakey devices.
//!
//! This module handles the creation and removal of device-mapper targets
//! that provide the fault injection capabilities of EvilDisk.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};
use crate::spec::{DelaySpec, FlakeySpec};

/// The path prefix for device-mapper devices.
const DM_DEV_PATH: &str = "/dev/mapper";

/// Create a dm-delay device.
///
/// dm-delay adds artificial latency to read and/or write operations.
///
/// # Arguments
///
/// * `name` - The name for the dm device (will appear as /dev/mapper/<name>)
/// * `underlying_device` - The device to layer dm-delay on top of
/// * `size_sectors` - The size in 512-byte sectors
/// * `delay` - The delay specification
///
/// # Returns
///
/// The path to the created device (/dev/mapper/<name>)
pub fn create_dm_delay(
    name: &str,
    underlying_device: &Path,
    size_sectors: u64,
    delay: &DelaySpec,
) -> Result<PathBuf> {
    log::debug!(
        "Creating dm-delay device '{}' on {:?} (read: {}ms, write: {}ms)",
        name,
        underlying_device,
        delay.read_ms,
        delay.write_ms
    );

    // dm-delay table format:
    // 0 <size_sectors> delay <device> <offset> <read_delay_ms> [<write_device> <write_offset> <write_delay_ms>]
    //
    // When write device is specified, we can have different delays for read and write.
    // Format: 0 <size> delay <dev> <offset> <read_delay> <dev> <offset> <write_delay>
    let device_str = underlying_device.to_string_lossy();
    let table = format!(
        "0 {} delay {} 0 {} {} 0 {}",
        size_sectors, device_str, delay.read_ms, device_str, delay.write_ms
    );

    create_dm_device(name, &table)?;

    let device_path = PathBuf::from(DM_DEV_PATH).join(name);
    log::info!("Created dm-delay device: {:?}", device_path);
    Ok(device_path)
}

/// Create a dm-flakey device.
///
/// dm-flakey alternates between normal operation and returning I/O errors.
///
/// # Arguments
///
/// * `name` - The name for the dm device (will appear as /dev/mapper/<name>)
/// * `underlying_device` - The device to layer dm-flakey on top of
/// * `size_sectors` - The size in 512-byte sectors
/// * `flakey` - The flakey specification
///
/// # Returns
///
/// The path to the created device (/dev/mapper/<name>)
pub fn create_dm_flakey(
    name: &str,
    underlying_device: &Path,
    size_sectors: u64,
    flakey: &FlakeySpec,
) -> Result<PathBuf> {
    log::debug!(
        "Creating dm-flakey device '{}' on {:?} (up: {}s, down: {}s, mode: {:?})",
        name,
        underlying_device,
        flakey.up_secs,
        flakey.down_secs,
        flakey.mode
    );

    // dm-flakey table format:
    // 0 <size_sectors> flakey <device> <offset> <up_interval> <down_interval> [<num_features> [<feature_args>]]
    //
    // Feature args can be:
    //   drop_writes - silently drop writes
    //   error_writes - return error on writes
    //   error_reads - return error on reads (kernel 4.15+)
    let device_str = underlying_device.to_string_lossy();
    let feature_args = flakey.feature_args();
    let table = format!(
        "0 {} flakey {} 0 {} {} {}",
        size_sectors,
        device_str,
        flakey.up_secs,
        flakey.down_secs,
        feature_args.join(" ")
    );

    create_dm_device(name, &table)?;

    let device_path = PathBuf::from(DM_DEV_PATH).join(name);
    log::info!("Created dm-flakey device: {:?}", device_path);
    Ok(device_path)
}

/// Create a device-mapper device using dmsetup.
///
/// # Arguments
///
/// * `name` - The name for the device
/// * `table` - The device-mapper table specification
fn create_dm_device(name: &str, table: &str) -> Result<()> {
    log::trace!("dmsetup create {} --table '{}'", name, table);

    let output = Command::new("dmsetup")
        .args(["create", name, "--table", table])
        .output()
        .map_err(|e| Error::DmCreate {
            name: name.to_string(),
            details: format!("Failed to execute dmsetup: {}", e),
        })?;

    if !output.status.success() {
        return Err(Error::DmCreate {
            name: name.to_string(),
            details: format!(
                "dmsetup create failed (exit code {:?})\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    // Wait for the device node to appear
    let device_path = PathBuf::from(DM_DEV_PATH).join(name);
    wait_for_device(&device_path)?;

    Ok(())
}

/// Remove a device-mapper device.
///
/// # Arguments
///
/// * `name` - The name of the device to remove
pub fn remove_dm_device(name: &str) -> Result<()> {
    log::debug!("Removing dm device: {}", name);

    let output = Command::new("dmsetup")
        .args(["remove", name])
        .output()
        .map_err(|e| Error::DmRemove {
            name: name.to_string(),
            details: format!("Failed to execute dmsetup: {}", e),
        })?;

    if !output.status.success() {
        return Err(Error::DmRemove {
            name: name.to_string(),
            details: format!(
                "dmsetup remove failed (exit code {:?})\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    log::info!("Removed dm device: {}", name);
    Ok(())
}

/// Wait for a device node to appear in /dev.
///
/// Device-mapper creates device nodes asynchronously via udev, so we need
/// to wait a short time for them to appear after dmsetup returns.
fn wait_for_device(path: &Path) -> Result<()> {
    use std::thread::sleep;
    use std::time::Duration;

    const MAX_ATTEMPTS: u32 = 50;
    const DELAY_MS: u64 = 100;

    for attempt in 0..MAX_ATTEMPTS {
        if path.exists() {
            log::trace!("Device {:?} appeared after {} attempts", path, attempt + 1);
            return Ok(());
        }
        sleep(Duration::from_millis(DELAY_MS));
    }

    Err(Error::DmCreate {
        name: path.to_string_lossy().to_string(),
        details: format!(
            "Device node {:?} did not appear after {}ms",
            path,
            MAX_ATTEMPTS as u64 * DELAY_MS
        ),
    })
}

/// Generate a unique name for a dm-delay device.
pub fn generate_dm_delay_name(unique_id: &str) -> String {
    format!("evildisk_{}_delay", unique_id)
}

/// Generate a unique name for a dm-flakey device.
pub fn generate_dm_flakey_name(unique_id: &str) -> String {
    format!("evildisk_{}_flakey", unique_id)
}

/// Check if a device-mapper device exists.
pub fn dm_device_exists(name: &str) -> bool {
    let path = PathBuf::from(DM_DEV_PATH).join(name);
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_dm_delay_name() {
        let name = generate_dm_delay_name("12345_abcd");
        assert_eq!(name, "evildisk_12345_abcd_delay");
    }

    #[test]
    fn test_generate_dm_flakey_name() {
        let name = generate_dm_flakey_name("12345_abcd");
        assert_eq!(name, "evildisk_12345_abcd_flakey");
    }

    #[test]
    fn test_dm_device_path() {
        let name = "evildisk_test";
        let expected = PathBuf::from("/dev/mapper/evildisk_test");
        assert_eq!(PathBuf::from(DM_DEV_PATH).join(name), expected);
    }

    // Integration tests that require root are in tests/integration.rs
}
