//! Builder for creating EvilDisk instances with a fluent API.
//!
//! # Example
//!
//! ```no_run
//! use evildisk::{EvilDisk, FlakeyMode};
//!
//! let disk = EvilDisk::builder()
//!     .size_mb(512)
//!     .delay_ms(0, 200)           // 200ms write delay
//!     .flakey(30, 5, FlakeyMode::Write)  // 30s up, 5s down
//!     .create()
//!     .expect("failed to create evil disk");
//!
//! let mount_path = disk.mount_path();
//! // Use the mount path for testing...
//! ```

use std::path::PathBuf;

use crate::disk::EvilDisk;
use crate::error::Result;
use crate::spec::{
    BehaviorSpec, DelaySpec, EvilDiskSpec, Filesystem, FlakeyMode, FlakeySpec, MountOptions,
};

/// Builder for creating [`EvilDisk`] instances.
///
/// Provides a fluent API for configuring the evil disk's size, behavior,
/// and mount options before creation.
#[derive(Debug, Clone)]
pub struct EvilDiskBuilder {
    size_mb: u64,
    fs: Filesystem,
    mount_dir: Option<PathBuf>,
    read_only: bool,
    delay: Option<DelaySpec>,
    flakey: Option<FlakeySpec>,
}

impl Default for EvilDiskBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl EvilDiskBuilder {
    /// Create a new builder with default settings.
    ///
    /// Default configuration:
    /// - Size: 512 MB
    /// - Filesystem: ext4
    /// - Mount directory: auto-generated temporary directory
    /// - Read-only: false
    /// - No delay or flakey behavior
    pub fn new() -> Self {
        Self {
            size_mb: 512,
            fs: Filesystem::Ext4,
            mount_dir: None,
            read_only: false,
            delay: None,
            flakey: None,
        }
    }

    /// Set the size of the disk image in megabytes.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use evildisk::EvilDisk;
    /// let disk = EvilDisk::builder()
    ///     .size_mb(1024)  // 1 GB
    ///     .create()?;
    /// # Ok::<(), evildisk::Error>(())
    /// ```
    pub fn size_mb(mut self, size: u64) -> Self {
        self.size_mb = size;
        self
    }

    /// Set the filesystem type.
    ///
    /// Currently only ext4 is supported.
    pub fn filesystem(mut self, fs: Filesystem) -> Self {
        self.fs = fs;
        self
    }

    /// Set the directory where the filesystem will be mounted.
    ///
    /// If not set, a temporary directory will be created automatically.
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use evildisk::EvilDisk;
    /// let disk = EvilDisk::builder()
    ///     .mount_dir("/mnt/evil")
    ///     .create()?;
    /// # Ok::<(), evildisk::Error>(())
    /// ```
    pub fn mount_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.mount_dir = Some(dir.into());
        self
    }

    /// Mount the filesystem as read-only.
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Add artificial latency to I/O operations.
    ///
    /// Uses dm-delay to inject delays into read and write operations.
    ///
    /// # Arguments
    ///
    /// * `read_ms` - Delay in milliseconds for read operations
    /// * `write_ms` - Delay in milliseconds for write operations
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use evildisk::EvilDisk;
    /// // 200ms write delay, no read delay
    /// let disk = EvilDisk::builder()
    ///     .delay_ms(0, 200)
    ///     .create()?;
    /// # Ok::<(), evildisk::Error>(())
    /// ```
    pub fn delay_ms(mut self, read_ms: u64, write_ms: u64) -> Self {
        self.delay = Some(DelaySpec::new(read_ms, write_ms));
        self
    }

    /// Add write-only delay.
    ///
    /// Convenience method equivalent to `delay_ms(0, write_ms)`.
    pub fn write_delay_ms(mut self, write_ms: u64) -> Self {
        self.delay = Some(DelaySpec::write_only(write_ms));
        self
    }

    /// Add read-only delay.
    ///
    /// Convenience method equivalent to `delay_ms(read_ms, 0)`.
    pub fn read_delay_ms(mut self, read_ms: u64) -> Self {
        self.delay = Some(DelaySpec::read_only(read_ms));
        self
    }

    /// Configure dm-flakey to inject I/O errors periodically.
    ///
    /// The device alternates between "up" periods where I/O works normally
    /// and "down" periods where I/O fails according to the specified mode.
    ///
    /// # Arguments
    ///
    /// * `up_secs` - Duration in seconds of normal operation
    /// * `down_secs` - Duration in seconds of I/O failures
    /// * `mode` - Which operations fail during down periods
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use evildisk::{EvilDisk, FlakeyMode};
    /// // Fail writes for 5 seconds every 30 seconds
    /// let disk = EvilDisk::builder()
    ///     .flakey(30, 5, FlakeyMode::Write)
    ///     .create()?;
    /// # Ok::<(), evildisk::Error>(())
    /// ```
    pub fn flakey(mut self, up_secs: u64, down_secs: u64, mode: FlakeyMode) -> Self {
        self.flakey = Some(FlakeySpec::new(up_secs, down_secs, mode));
        self
    }

    /// Configure dm-flakey with write errors only.
    ///
    /// Convenience method equivalent to `flakey(up_secs, down_secs, FlakeyMode::Write)`.
    pub fn flakey_write(mut self, up_secs: u64, down_secs: u64) -> Self {
        self.flakey = Some(FlakeySpec::new(up_secs, down_secs, FlakeyMode::Write));
        self
    }

    /// Configure dm-flakey with read errors only.
    ///
    /// Convenience method equivalent to `flakey(up_secs, down_secs, FlakeyMode::Read)`.
    pub fn flakey_read(mut self, up_secs: u64, down_secs: u64) -> Self {
        self.flakey = Some(FlakeySpec::new(up_secs, down_secs, FlakeyMode::Read));
        self
    }

    /// Build the specification from the current builder state.
    pub fn build_spec(&self) -> EvilDiskSpec {
        EvilDiskSpec {
            size_mb: self.size_mb,
            fs: self.fs,
            mount_opts: MountOptions {
                dir: self.mount_dir.clone(),
                read_only: self.read_only,
            },
            behavior: BehaviorSpec {
                delay: self.delay,
                flakey: self.flakey,
            },
        }
    }

    /// Create the EvilDisk with the configured settings.
    ///
    /// This will:
    /// 1. Check for root privileges
    /// 2. Create a sparse backing file
    /// 3. Attach a loop device
    /// 4. Create device-mapper devices (dm-flakey and/or dm-delay)
    /// 5. Format with the specified filesystem
    /// 6. Mount the filesystem
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - Not running as root
    /// - The specification is invalid
    /// - Any system operation fails
    ///
    /// # Example
    ///
    /// ```no_run
    /// # use evildisk::EvilDisk;
    /// let disk = EvilDisk::builder()
    ///     .size_mb(256)
    ///     .create()?;
    ///
    /// println!("Mount path: {:?}", disk.mount_path());
    /// # Ok::<(), evildisk::Error>(())
    /// ```
    pub fn create(self) -> Result<EvilDisk> {
        let spec = self.build_spec();
        EvilDisk::create(spec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_builder() {
        let builder = EvilDiskBuilder::new();
        let spec = builder.build_spec();

        assert_eq!(spec.size_mb, 512);
        assert_eq!(spec.fs, Filesystem::Ext4);
        assert!(spec.mount_opts.dir.is_none());
        assert!(!spec.mount_opts.read_only);
        assert!(spec.behavior.delay.is_none());
        assert!(spec.behavior.flakey.is_none());
    }

    #[test]
    fn test_builder_size() {
        let spec = EvilDiskBuilder::new().size_mb(1024).build_spec();
        assert_eq!(spec.size_mb, 1024);
    }

    #[test]
    fn test_builder_delay() {
        let spec = EvilDiskBuilder::new().delay_ms(100, 200).build_spec();

        let delay = spec.behavior.delay.expect("delay should be set");
        assert_eq!(delay.read_ms, 100);
        assert_eq!(delay.write_ms, 200);
    }

    #[test]
    fn test_builder_write_delay() {
        let spec = EvilDiskBuilder::new().write_delay_ms(500).build_spec();

        let delay = spec.behavior.delay.expect("delay should be set");
        assert_eq!(delay.read_ms, 0);
        assert_eq!(delay.write_ms, 500);
    }

    #[test]
    fn test_builder_flakey() {
        let spec = EvilDiskBuilder::new()
            .flakey(30, 5, FlakeyMode::ReadWrite)
            .build_spec();

        let flakey = spec.behavior.flakey.expect("flakey should be set");
        assert_eq!(flakey.up_secs, 30);
        assert_eq!(flakey.down_secs, 5);
        assert_eq!(flakey.mode, FlakeyMode::ReadWrite);
    }

    #[test]
    fn test_builder_mount_dir() {
        let spec = EvilDiskBuilder::new().mount_dir("/mnt/test").build_spec();

        assert_eq!(spec.mount_opts.dir, Some(PathBuf::from("/mnt/test")));
    }

    #[test]
    fn test_builder_read_only() {
        let spec = EvilDiskBuilder::new().read_only().build_spec();
        assert!(spec.mount_opts.read_only);
    }

    #[test]
    fn test_builder_chaining() {
        let spec = EvilDiskBuilder::new()
            .size_mb(256)
            .delay_ms(0, 100)
            .flakey(10, 2, FlakeyMode::Write)
            .mount_dir("/tmp/test")
            .read_only()
            .build_spec();

        assert_eq!(spec.size_mb, 256);
        assert!(spec.behavior.delay.is_some());
        assert!(spec.behavior.flakey.is_some());
        assert_eq!(spec.mount_opts.dir, Some(PathBuf::from("/tmp/test")));
        assert!(spec.mount_opts.read_only);
    }

    #[test]
    fn test_built_spec_is_valid() {
        let spec = EvilDiskBuilder::new()
            .size_mb(512)
            .delay_ms(0, 200)
            .build_spec();

        assert!(spec.validate().is_ok());
    }
}
