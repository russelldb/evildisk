//! Loop device operations for attaching and detaching backing files.
//!
//! This module handles the creation and removal of loop devices that
//! map a regular file to a block device.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};

/// Attach a backing file to a loop device.
///
/// Uses `losetup` to find an available loop device and attach the
/// backing file to it.
///
/// # Arguments
///
/// * `backing_file` - Path to the backing file to attach
///
/// # Returns
///
/// The path to the attached loop device (e.g., `/dev/loop0`).
pub fn attach_loop_device(backing_file: &Path) -> Result<PathBuf> {
    log::debug!("Attaching loop device for {:?}", backing_file);

    let output = Command::new("losetup")
        .arg("--find")
        .arg("--show")
        .arg(backing_file)
        .output()
        .map_err(|e| Error::LoopAttach {
            path: backing_file.to_path_buf(),
            details: format!("Failed to execute losetup: {}", e),
        })?;

    if !output.status.success() {
        return Err(Error::LoopAttach {
            path: backing_file.to_path_buf(),
            details: format!(
                "losetup failed with exit code {:?}\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    let loop_device = String::from_utf8_lossy(&output.stdout).trim().to_string();

    if loop_device.is_empty() {
        return Err(Error::LoopAttach {
            path: backing_file.to_path_buf(),
            details: "losetup returned empty output".to_string(),
        });
    }

    let loop_path = PathBuf::from(&loop_device);

    log::info!(
        "Attached loop device {:?} for backing file {:?}",
        loop_path,
        backing_file
    );

    Ok(loop_path)
}

/// Detach a loop device.
///
/// Uses `losetup -d` to detach the loop device.
///
/// # Arguments
///
/// * `loop_device` - Path to the loop device to detach (e.g., `/dev/loop0`)
pub fn detach_loop_device(loop_device: &Path) -> Result<()> {
    log::debug!("Detaching loop device {:?}", loop_device);

    let output = Command::new("losetup")
        .arg("-d")
        .arg(loop_device)
        .output()
        .map_err(|e| Error::LoopDetach {
            device: loop_device.to_path_buf(),
            details: format!("Failed to execute losetup: {}", e),
        })?;

    if !output.status.success() {
        return Err(Error::LoopDetach {
            device: loop_device.to_path_buf(),
            details: format!(
                "losetup -d failed with exit code {:?}\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    log::info!("Detached loop device {:?}", loop_device);
    Ok(())
}

/// Get information about a loop device.
///
/// Returns the backing file path for the given loop device, or None if
/// the device is not set up.
#[allow(dead_code)]
pub fn get_loop_info(loop_device: &Path) -> Result<Option<PathBuf>> {
    let output = Command::new("losetup")
        .arg("--list")
        .arg("--output")
        .arg("BACK-FILE")
        .arg("--noheadings")
        .arg(loop_device)
        .output()
        .map_err(|e| Error::LoopDetach {
            device: loop_device.to_path_buf(),
            details: format!("Failed to execute losetup: {}", e),
        })?;

    if !output.status.success() {
        // If the loop device doesn't exist or isn't set up, return None
        return Ok(None);
    }

    let backing_file = String::from_utf8_lossy(&output.stdout).trim().to_string();

    if backing_file.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(backing_file)))
    }
}

#[cfg(test)]
mod tests {
    // Note: These tests require root privileges and are gated behind
    // the `privileged-tests` feature.

    #[test]
    #[cfg(target_os = "linux")]
    fn test_losetup_command_exists() {
        use std::process::Command;
        // Verify losetup is available on the system
        let output = Command::new("which").arg("losetup").output();
        assert!(output.is_ok(), "losetup command should be available");
        assert!(
            output.unwrap().status.success(),
            "losetup should be found in PATH"
        );
    }

    #[test]
    #[cfg(all(target_os = "linux", feature = "privileged-tests"))]
    fn test_attach_and_detach_loop_device() {
        use super::{attach_loop_device, detach_loop_device, get_loop_info};
        use crate::ops::backing::{create_backing_file, remove_backing_file};

        let temp_dir = tempfile::tempdir().unwrap();
        let backing_path = temp_dir.path().join("test.img");

        // Create backing file
        create_backing_file(&backing_path, 10 * 1024 * 1024).unwrap();

        // Attach loop device
        let loop_device = attach_loop_device(&backing_path).unwrap();
        assert!(loop_device.exists());
        assert!(loop_device.to_string_lossy().starts_with("/dev/loop"));

        // Verify it's attached
        let info = get_loop_info(&loop_device).unwrap();
        assert!(info.is_some());

        // Detach
        detach_loop_device(&loop_device).unwrap();

        // Note: We don't verify detachment via get_loop_info because
        // losetup --list can return stale data immediately after detach.
        // The detach_loop_device call succeeding is sufficient verification.

        // Cleanup
        remove_backing_file(&backing_path).unwrap();
    }
}
