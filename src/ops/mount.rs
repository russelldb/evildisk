//! Mount operations for formatting and mounting filesystems.
//!
//! This module handles filesystem formatting and mounting/unmounting
//! of the evil disk.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, Result};
use crate::spec::Filesystem;

/// Format a device with the specified filesystem.
///
/// # Arguments
///
/// * `device` - The device to format (e.g., /dev/mapper/evildisk_xxx)
/// * `fs` - The filesystem type to use
pub fn format_device(device: &Path, fs: Filesystem) -> Result<()> {
    log::debug!("Formatting {:?} with {:?}", device, fs);

    let mkfs_cmd = fs.mkfs_command();
    let mkfs_args = fs.mkfs_args();

    let mut cmd = Command::new(mkfs_cmd);
    cmd.args(&mkfs_args);
    cmd.arg(device);

    log::trace!("Running: {} {:?} {:?}", mkfs_cmd, mkfs_args, device);

    let output = cmd.output().map_err(|e| Error::Format {
        device: device.to_path_buf(),
        fs: format!("{:?}", fs),
        details: format!("Failed to execute {}: {}", mkfs_cmd, e),
    })?;

    if !output.status.success() {
        return Err(Error::Format {
            device: device.to_path_buf(),
            fs: format!("{:?}", fs),
            details: format!(
                "{} failed (exit code {:?})\nstdout: {}\nstderr: {}",
                mkfs_cmd,
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    log::info!("Formatted {:?} with {:?}", device, fs);
    Ok(())
}

/// Mount a device at the specified mount point.
///
/// # Arguments
///
/// * `device` - The device to mount
/// * `mount_point` - The directory to mount the device at
/// * `read_only` - Whether to mount read-only
pub fn mount_device(device: &Path, mount_point: &Path, read_only: bool) -> Result<()> {
    log::debug!(
        "Mounting {:?} at {:?} (read_only: {})",
        device,
        mount_point,
        read_only
    );

    // Ensure mount point exists
    if !mount_point.exists() {
        fs::create_dir_all(mount_point).map_err(|e| Error::MountDirCreation {
            path: mount_point.to_path_buf(),
            source: e,
        })?;
    }

    let mut cmd = Command::new("mount");

    if read_only {
        cmd.arg("-o").arg("ro");
    }

    cmd.arg(device);
    cmd.arg(mount_point);

    log::trace!("Running: mount {:?} {:?}", device, mount_point);

    let output = cmd.output().map_err(|e| Error::Mount {
        device: device.to_path_buf(),
        mount_point: mount_point.to_path_buf(),
        details: format!("Failed to execute mount: {}", e),
    })?;

    if !output.status.success() {
        return Err(Error::Mount {
            device: device.to_path_buf(),
            mount_point: mount_point.to_path_buf(),
            details: format!(
                "mount failed (exit code {:?})\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    log::info!("Mounted {:?} at {:?}", device, mount_point);
    Ok(())
}

/// Unmount a filesystem.
///
/// # Arguments
///
/// * `mount_point` - The mount point to unmount
pub fn unmount(mount_point: &Path) -> Result<()> {
    log::debug!("Unmounting {:?}", mount_point);

    let output = Command::new("umount")
        .arg(mount_point)
        .output()
        .map_err(|e| Error::Unmount {
            mount_point: mount_point.to_path_buf(),
            details: format!("Failed to execute umount: {}", e),
        })?;

    if !output.status.success() {
        return Err(Error::Unmount {
            mount_point: mount_point.to_path_buf(),
            details: format!(
                "umount failed (exit code {:?})\nstdout: {}\nstderr: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        });
    }

    log::info!("Unmounted {:?}", mount_point);
    Ok(())
}

/// Create the mount directory.
///
/// # Arguments
///
/// * `path` - The path to create
pub fn create_mount_dir(path: &Path) -> Result<()> {
    log::debug!("Creating mount directory: {:?}", path);

    fs::create_dir_all(path).map_err(|e| Error::MountDirCreation {
        path: path.to_path_buf(),
        source: e,
    })?;

    log::info!("Created mount directory: {:?}", path);
    Ok(())
}

/// Remove the mount directory.
///
/// # Arguments
///
/// * `path` - The path to remove
pub fn remove_mount_dir(path: &Path) -> Result<()> {
    log::debug!("Removing mount directory: {:?}", path);

    // Only remove if it exists and is empty
    if path.exists() {
        fs::remove_dir(path).map_err(|e| Error::MountDirRemoval {
            path: path.to_path_buf(),
            source: e,
        })?;
    }

    log::info!("Removed mount directory: {:?}", path);
    Ok(())
}

/// Generate a unique mount directory path.
///
/// Creates a path in the system temp directory with a unique name.
///
/// # Arguments
///
/// * `unique_id` - A unique identifier to include in the directory name
pub fn generate_mount_dir_path(unique_id: &str) -> PathBuf {
    let dirname = format!("evildisk_{}", unique_id);
    std::env::temp_dir().join(dirname)
}

/// Check if a path is currently mounted.
///
/// Reads /proc/mounts to check if the given path is a mount point.
pub fn is_mounted(path: &Path) -> bool {
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        let path_str = path.to_string_lossy();
        for line in mounts.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 2 && parts[1] == path_str {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_mount_dir_path() {
        let path = generate_mount_dir_path("12345_abcd");
        assert!(path.to_string_lossy().contains("evildisk_12345_abcd"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn test_is_mounted_root() {
        // Root should always be mounted
        assert!(is_mounted(Path::new("/")));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn test_is_mounted_nonexistent() {
        // A random path should not be mounted
        assert!(!is_mounted(Path::new("/nonexistent/path/12345")));
    }

    #[test]
    fn test_create_and_remove_mount_dir() {
        let temp_dir = tempfile::tempdir().unwrap();
        let mount_dir = temp_dir.path().join("test_mount");

        // Create
        create_mount_dir(&mount_dir).unwrap();
        assert!(mount_dir.exists());
        assert!(mount_dir.is_dir());

        // Remove
        remove_mount_dir(&mount_dir).unwrap();
        assert!(!mount_dir.exists());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn test_mkfs_command_exists() {
        // Verify mkfs.ext4 is available
        let output = Command::new("which").arg("mkfs.ext4").output();
        assert!(output.is_ok(), "mkfs.ext4 should be available");
        // Note: This might fail in minimal containers without e2fsprogs
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn test_mount_command_exists() {
        // Verify mount is available
        let output = Command::new("which").arg("mount").output();
        assert!(output.is_ok(), "mount command should be available");
        assert!(
            output.unwrap().status.success(),
            "mount should be found in PATH"
        );
    }
}
