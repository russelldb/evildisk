//! Specification types for EvilDisk configuration.
//!
//! These types define the desired behavior of the evil disk, including
//! size, filesystem type, mount options, and fault injection behaviors.

use std::path::PathBuf;

/// Complete specification for creating an EvilDisk.
#[derive(Debug, Clone)]
pub struct EvilDiskSpec {
    /// Size of the disk image in megabytes.
    pub size_mb: u64,

    /// Filesystem to format the disk with.
    pub fs: Filesystem,

    /// Mount options for the filesystem.
    pub mount_opts: MountOptions,

    /// Fault injection behavior specification.
    pub behavior: BehaviorSpec,
}

impl Default for EvilDiskSpec {
    fn default() -> Self {
        Self {
            size_mb: 512,
            fs: Filesystem::default(),
            mount_opts: MountOptions::default(),
            behavior: BehaviorSpec::default(),
        }
    }
}

impl EvilDiskSpec {
    /// Validate the specification, returning an error message if invalid.
    pub fn validate(&self) -> Result<(), String> {
        if self.size_mb == 0 {
            return Err("size_mb must be greater than 0".to_string());
        }

        if self.size_mb > 1024 * 1024 {
            // 1 TB limit as sanity check
            return Err("size_mb exceeds maximum of 1TB".to_string());
        }

        if let Some(ref delay) = self.behavior.delay {
            if delay.read_ms > 60_000 || delay.write_ms > 60_000 {
                return Err("delay values must not exceed 60000ms".to_string());
            }
        }

        if let Some(ref flakey) = self.behavior.flakey {
            if flakey.up_secs == 0 && flakey.down_secs == 0 {
                return Err("flakey up_secs and down_secs cannot both be 0".to_string());
            }
        }

        Ok(())
    }

    /// Calculate the size in bytes.
    pub fn size_bytes(&self) -> u64 {
        self.size_mb * 1024 * 1024
    }

    /// Calculate the size in 512-byte sectors.
    pub fn size_sectors(&self) -> u64 {
        self.size_bytes() / 512
    }
}

/// Supported filesystems for the evil disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filesystem {
    /// ext4 filesystem (default, recommended for testing).
    #[default]
    Ext4,
}

impl Filesystem {
    /// Get the mkfs command for this filesystem.
    pub fn mkfs_command(&self) -> &'static str {
        match self {
            Filesystem::Ext4 => "mkfs.ext4",
        }
    }

    /// Get additional mkfs arguments for this filesystem.
    pub fn mkfs_args(&self) -> Vec<&'static str> {
        match self {
            // -F: force (don't ask questions)
            // -q: quiet
            Filesystem::Ext4 => vec!["-F", "-q"],
        }
    }
}

/// Options for mounting the filesystem.
#[derive(Debug, Clone, Default)]
pub struct MountOptions {
    /// Directory to mount the filesystem at.
    /// If None, a temporary directory will be created.
    pub dir: Option<PathBuf>,

    /// Mount the filesystem read-only.
    pub read_only: bool,
}

/// Specification for fault injection behaviors.
#[derive(Debug, Clone, Default)]
pub struct BehaviorSpec {
    /// Delay specification for adding latency to I/O operations.
    pub delay: Option<DelaySpec>,

    /// Flakey specification for injecting I/O errors.
    pub flakey: Option<FlakeySpec>,
}

impl BehaviorSpec {
    /// Returns true if no fault injection is configured.
    pub fn is_empty(&self) -> bool {
        self.delay.is_none() && self.flakey.is_none()
    }
}

/// Specification for dm-delay behavior.
///
/// Adds artificial latency to read and/or write operations.
#[derive(Debug, Clone, Copy)]
pub struct DelaySpec {
    /// Delay in milliseconds for read operations.
    pub read_ms: u64,

    /// Delay in milliseconds for write operations.
    pub write_ms: u64,
}

impl DelaySpec {
    /// Create a new delay spec with the given read and write delays.
    pub fn new(read_ms: u64, write_ms: u64) -> Self {
        Self { read_ms, write_ms }
    }

    /// Create a delay spec with only write delay.
    pub fn write_only(write_ms: u64) -> Self {
        Self {
            read_ms: 0,
            write_ms,
        }
    }

    /// Create a delay spec with only read delay.
    pub fn read_only(read_ms: u64) -> Self {
        Self {
            read_ms,
            write_ms: 0,
        }
    }

    /// Returns true if this spec has any non-zero delays.
    pub fn has_delay(&self) -> bool {
        self.read_ms > 0 || self.write_ms > 0
    }
}

/// Specification for dm-flakey behavior.
///
/// Alternates between "up" periods where I/O works normally and
/// "down" periods where I/O fails according to the configured mode.
#[derive(Debug, Clone, Copy)]
pub struct FlakeySpec {
    /// Duration in seconds of the "up" period where I/O works normally.
    pub up_secs: u64,

    /// Duration in seconds of the "down" period where I/O fails.
    pub down_secs: u64,

    /// Which operations should fail during the down period.
    pub mode: FlakeyMode,
}

impl FlakeySpec {
    /// Create a new flakey spec.
    pub fn new(up_secs: u64, down_secs: u64, mode: FlakeyMode) -> Self {
        Self {
            up_secs,
            down_secs,
            mode,
        }
    }

    /// Get the dm-flakey feature arguments for this mode.
    pub fn feature_args(&self) -> Vec<&'static str> {
        match self.mode {
            FlakeyMode::Read => vec!["1", "error_reads"],
            FlakeyMode::Write => vec!["1", "error_writes"],
            FlakeyMode::ReadWrite => vec!["2", "error_reads", "error_writes"],
        }
    }
}

/// Determines which I/O operations fail during dm-flakey's "down" period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlakeyMode {
    /// Only read operations fail during the down period.
    Read,

    /// Only write operations fail during the down period (default).
    #[default]
    Write,

    /// Both read and write operations fail during the down period.
    ReadWrite,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_spec_is_valid() {
        let spec = EvilDiskSpec::default();
        assert!(spec.validate().is_ok());
    }

    #[test]
    fn test_zero_size_is_invalid() {
        let mut spec = EvilDiskSpec::default();
        spec.size_mb = 0;
        assert!(spec.validate().is_err());
    }

    #[test]
    fn test_huge_size_is_invalid() {
        let mut spec = EvilDiskSpec::default();
        spec.size_mb = 2 * 1024 * 1024; // 2 TB
        assert!(spec.validate().is_err());
    }

    #[test]
    fn test_size_calculations() {
        let mut spec = EvilDiskSpec::default();
        spec.size_mb = 1024; // 1 GB

        assert_eq!(spec.size_bytes(), 1024 * 1024 * 1024);
        assert_eq!(spec.size_sectors(), 2 * 1024 * 1024); // 2M sectors
    }

    #[test]
    fn test_delay_spec() {
        let delay = DelaySpec::new(100, 200);
        assert!(delay.has_delay());

        let no_delay = DelaySpec::new(0, 0);
        assert!(!no_delay.has_delay());
    }

    #[test]
    fn test_flakey_feature_args() {
        let write = FlakeySpec::new(30, 5, FlakeyMode::Write);
        assert_eq!(write.feature_args(), vec!["1", "error_writes"]);

        let read = FlakeySpec::new(30, 5, FlakeyMode::Read);
        assert_eq!(read.feature_args(), vec!["1", "error_reads"]);

        let both = FlakeySpec::new(30, 5, FlakeyMode::ReadWrite);
        assert_eq!(
            both.feature_args(),
            vec!["2", "error_reads", "error_writes"]
        );
    }

    #[test]
    fn test_behavior_is_empty() {
        let empty = BehaviorSpec::default();
        assert!(empty.is_empty());

        let with_delay = BehaviorSpec {
            delay: Some(DelaySpec::new(0, 100)),
            flakey: None,
        };
        assert!(!with_delay.is_empty());
    }
}
