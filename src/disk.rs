//! The main EvilDisk struct and its implementation.
//!
//! This module contains the core `EvilDisk` type that represents a mounted
//! evil disk with fault injection capabilities.

use std::path::{Path, PathBuf};

use crate::builder::EvilDiskBuilder;
use crate::error::{Error, Result};
use crate::ops;
use crate::spec::EvilDiskSpec;

/// A mounted evil disk with fault injection capabilities.
///
/// `EvilDisk` represents a temporary filesystem mountpoint backed by a
/// device-mapper stack that can inject faults (latency, I/O errors) at
/// the block layer.
///
/// # Lifecycle
///
/// 1. Create an `EvilDisk` using [`EvilDisk::builder()`] or [`EvilDisk::create()`]
/// 2. Use [`mount_path()`](EvilDisk::mount_path) to get the path for file operations
/// 3. Call [`teardown()`](EvilDisk::teardown) explicitly, or let `Drop` handle cleanup
///
/// # Example
///
/// ```no_run
/// use evildisk::EvilDisk;
///
/// let disk = EvilDisk::builder()
///     .size_mb(256)
///     .delay_ms(0, 100)  // 100ms write delay
///     .create()?;
///
/// // Write files to the evil disk
/// std::fs::write(disk.mount_path().join("test.txt"), b"hello")?;
///
/// // Explicit teardown (or just let it drop)
/// disk.teardown()?;
/// # Ok::<(), evildisk::Error>(())
/// ```
#[derive(Debug)]
pub struct EvilDisk {
    /// Internal state tracking resources for cleanup
    inner: Option<EvilDiskInner>,
}

/// Internal state for EvilDisk, separated to allow moving out during teardown.
#[derive(Debug)]
struct EvilDiskInner {
    /// Path to the sparse backing file
    backing_file: PathBuf,

    /// Path to the attached loop device (e.g., /dev/loop0)
    loop_device: PathBuf,

    /// Name of the dm-flakey device (if created)
    dm_flakey_name: Option<String>,

    /// Name of the dm-delay device (if created)
    dm_delay_name: Option<String>,

    /// Path to the mount directory
    mount_path: PathBuf,

    /// Path to the topmost device (the one that was formatted and mounted)
    top_device: PathBuf,

    /// Whether the filesystem is currently mounted
    mounted: bool,
}

impl EvilDisk {
    /// Create a new EvilDiskBuilder for fluent configuration.
    ///
    /// # Example
    ///
    /// ```no_run
    /// use evildisk::{EvilDisk, FlakeyMode};
    ///
    /// let disk = EvilDisk::builder()
    ///     .size_mb(512)
    ///     .delay_ms(0, 200)
    ///     .flakey(30, 5, FlakeyMode::Write)
    ///     .create()?;
    /// # Ok::<(), evildisk::Error>(())
    /// ```
    pub fn builder() -> EvilDiskBuilder {
        EvilDiskBuilder::new()
    }

    /// Create an EvilDisk from a specification.
    ///
    /// This is the main creation method that:
    /// 1. Checks for root privileges
    /// 2. Creates a sparse backing file
    /// 3. Attaches a loop device
    /// 4. Creates device-mapper devices (dm-flakey, dm-delay) as needed
    /// 5. Formats the device with ext4
    /// 6. Mounts the filesystem
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - Not running as root (requires CAP_SYS_ADMIN)
    /// - The specification is invalid
    /// - Any system operation fails
    ///
    /// On error, any partially created resources are cleaned up.
    pub fn create(spec: EvilDiskSpec) -> Result<Self> {
        // Validate the spec first
        spec.validate().map_err(Error::InvalidSpec)?;

        // Check privileges
        ops::check_privileges()?;

        // Generate unique identifier for this instance
        let unique_id = generate_unique_id();

        // Track state for cleanup on error
        let mut state = CreationState::new();

        // Execute creation with cleanup on error
        match Self::create_inner(&spec, &unique_id, &mut state) {
            Ok(disk) => Ok(disk),
            Err(e) => {
                // Clean up any partially created resources
                log::warn!("Creation failed, cleaning up: {}", e);
                state.cleanup();
                Err(e)
            }
        }
    }

    /// Internal creation logic, separated for cleanup handling.
    fn create_inner(
        spec: &EvilDiskSpec,
        unique_id: &str,
        state: &mut CreationState,
    ) -> Result<Self> {
        let size_bytes = spec.size_bytes();
        let size_sectors = spec.size_sectors();

        // 1. Create backing file
        let backing_file_path = ops::generate_backing_file_path(unique_id);
        let backing_file = ops::create_backing_file(&backing_file_path, size_bytes)?;
        state.backing_file = Some(backing_file.clone());

        // 2. Attach loop device
        let loop_device = ops::attach_loop_device(&backing_file)?;
        state.loop_device = Some(loop_device.clone());

        // Track the current "bottom" device for stacking
        let mut current_device = loop_device.clone();

        // 3. Create dm-flakey if configured (bottom of the stack)
        let dm_flakey_name = if let Some(ref flakey) = spec.behavior.flakey {
            let name = ops::generate_dm_flakey_name(unique_id);
            let device = ops::create_dm_flakey(&name, &current_device, size_sectors, flakey)?;
            state.dm_flakey_name = Some(name.clone());
            current_device = device;
            Some(name)
        } else {
            None
        };

        // 4. Create dm-delay if configured (on top of flakey or loop)
        let dm_delay_name = if let Some(ref delay) = spec.behavior.delay {
            // Only create if there's actual delay configured
            if delay.has_delay() {
                let name = ops::generate_dm_delay_name(unique_id);
                let device = ops::create_dm_delay(&name, &current_device, size_sectors, delay)?;
                state.dm_delay_name = Some(name.clone());
                current_device = device;
                Some(name)
            } else {
                None
            }
        } else {
            None
        };

        // The topmost device is what we format and mount
        let top_device = current_device;

        // 5. Format the device
        ops::format_device(&top_device, spec.fs)?;

        // 6. Create mount directory
        let mount_path = spec
            .mount_opts
            .dir
            .clone()
            .unwrap_or_else(|| ops::generate_mount_dir_path(unique_id));
        ops::create_mount_dir(&mount_path)?;
        state.mount_path = Some(mount_path.clone());

        // 7. Mount the filesystem
        ops::mount_device(&top_device, &mount_path, spec.mount_opts.read_only)?;
        state.mounted = true;

        log::info!(
            "Created EvilDisk: mount_path={:?}, device={:?}",
            mount_path,
            top_device
        );

        // Clear state so cleanup doesn't run (we're taking ownership)
        state.clear();

        Ok(Self {
            inner: Some(EvilDiskInner {
                backing_file,
                loop_device,
                dm_flakey_name,
                dm_delay_name,
                mount_path,
                top_device,
                mounted: true,
            }),
        })
    }

    /// Get the path where the filesystem is mounted.
    ///
    /// Use this path to read/write files on the evil disk.
    ///
    /// # Panics
    ///
    /// Panics if called after teardown.
    pub fn mount_path(&self) -> &Path {
        &self
            .inner
            .as_ref()
            .expect("EvilDisk already torn down")
            .mount_path
    }

    /// Get the path to the topmost device-mapper device.
    ///
    /// This is the block device that was formatted and mounted.
    ///
    /// # Panics
    ///
    /// Panics if called after teardown.
    pub fn device_path(&self) -> &Path {
        &self
            .inner
            .as_ref()
            .expect("EvilDisk already torn down")
            .top_device
    }

    /// Get the path to the loop device.
    ///
    /// # Panics
    ///
    /// Panics if called after teardown.
    pub fn loop_path(&self) -> &Path {
        &self
            .inner
            .as_ref()
            .expect("EvilDisk already torn down")
            .loop_device
    }

    /// Explicitly tear down the evil disk.
    ///
    /// This unmounts the filesystem, removes device-mapper devices,
    /// detaches the loop device, and deletes the backing file.
    ///
    /// It's recommended to call this explicitly to handle any errors
    /// during cleanup. If not called, `Drop` will attempt cleanup
    /// but cannot report errors.
    ///
    /// # Errors
    ///
    /// Returns an error if any cleanup step fails. Even on error,
    /// cleanup continues for remaining resources.
    pub fn teardown(mut self) -> Result<()> {
        self.teardown_inner()
    }

    /// Internal teardown logic, can be called from Drop.
    fn teardown_inner(&mut self) -> Result<()> {
        let inner = match self.inner.take() {
            Some(inner) => inner,
            None => return Ok(()), // Already torn down
        };

        let mut errors = Vec::new();

        // 1. Unmount
        if inner.mounted {
            if let Err(e) = ops::unmount(&inner.mount_path) {
                log::error!("Failed to unmount {:?}: {}", inner.mount_path, e);
                errors.push(format!("unmount: {}", e));
            }
        }

        // 2. Remove dm-delay (top of stack)
        if let Some(ref name) = inner.dm_delay_name {
            if let Err(e) = ops::remove_dm_device(name) {
                log::error!("Failed to remove dm-delay '{}': {}", name, e);
                errors.push(format!("dm-delay: {}", e));
            }
        }

        // 3. Remove dm-flakey
        if let Some(ref name) = inner.dm_flakey_name {
            if let Err(e) = ops::remove_dm_device(name) {
                log::error!("Failed to remove dm-flakey '{}': {}", name, e);
                errors.push(format!("dm-flakey: {}", e));
            }
        }

        // 4. Detach loop device
        if let Err(e) = ops::detach_loop_device(&inner.loop_device) {
            log::error!(
                "Failed to detach loop device {:?}: {}",
                inner.loop_device,
                e
            );
            errors.push(format!("loop: {}", e));
        }

        // 5. Remove backing file
        if let Err(e) = ops::remove_backing_file(&inner.backing_file) {
            log::error!(
                "Failed to remove backing file {:?}: {}",
                inner.backing_file,
                e
            );
            errors.push(format!("backing file: {}", e));
        }

        // 6. Remove mount directory
        if let Err(e) = ops::remove_mount_dir(&inner.mount_path) {
            log::error!("Failed to remove mount dir {:?}: {}", inner.mount_path, e);
            errors.push(format!("mount dir: {}", e));
        }

        if errors.is_empty() {
            log::info!("EvilDisk teardown complete");
            Ok(())
        } else {
            Err(Error::TeardownIncomplete(errors.join("; ")))
        }
    }
}

impl Drop for EvilDisk {
    fn drop(&mut self) {
        if self.inner.is_some() {
            if let Err(e) = self.teardown_inner() {
                // Can't return error from Drop, so just log it
                eprintln!("evildisk: teardown failed during drop: {}", e);
            }
        }
    }
}

/// Generate a unique identifier for this EvilDisk instance.
///
/// Format: `{pid}_{random8chars}`
fn generate_unique_id() -> String {
    use rand::Rng;

    let pid = std::process::id();
    let random: u32 = rand::thread_rng().gen();
    format!("{}_{:08x}", pid, random)
}

/// Temporary state during creation for cleanup on error.
struct CreationState {
    backing_file: Option<PathBuf>,
    loop_device: Option<PathBuf>,
    dm_flakey_name: Option<String>,
    dm_delay_name: Option<String>,
    mount_path: Option<PathBuf>,
    mounted: bool,
}

impl CreationState {
    fn new() -> Self {
        Self {
            backing_file: None,
            loop_device: None,
            dm_flakey_name: None,
            dm_delay_name: None,
            mount_path: None,
            mounted: false,
        }
    }

    /// Clear the state (called on success to prevent cleanup).
    fn clear(&mut self) {
        self.backing_file = None;
        self.loop_device = None;
        self.dm_flakey_name = None;
        self.dm_delay_name = None;
        self.mount_path = None;
        self.mounted = false;
    }

    /// Clean up any resources that were created.
    fn cleanup(&mut self) {
        // Reverse order of creation

        if self.mounted {
            if let Some(ref path) = self.mount_path {
                let _ = ops::unmount(path);
            }
        }

        if let Some(ref name) = self.dm_delay_name {
            let _ = ops::remove_dm_device(name);
        }

        if let Some(ref name) = self.dm_flakey_name {
            let _ = ops::remove_dm_device(name);
        }

        if let Some(ref device) = self.loop_device {
            let _ = ops::detach_loop_device(device);
        }

        if let Some(ref path) = self.backing_file {
            let _ = ops::remove_backing_file(path);
        }

        if let Some(ref path) = self.mount_path {
            let _ = ops::remove_mount_dir(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_unique_id() {
        let id1 = generate_unique_id();
        let id2 = generate_unique_id();

        // Should contain the PID
        let pid = std::process::id().to_string();
        assert!(id1.starts_with(&pid));
        assert!(id2.starts_with(&pid));

        // Should be different (random part)
        assert_ne!(id1, id2);
    }

    #[test]
    fn test_creation_state_cleanup() {
        // Just verify it doesn't panic on empty state
        let mut state = CreationState::new();
        state.cleanup();
    }
}
