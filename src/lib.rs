//! EvilDisk - Create hostile/realistic bad disk mountpoints for testing.
//!
//! EvilDisk creates temporary filesystem mountpoints whose backing storage
//! behaves like a hostile or realistic bad disk (slow writes, latency spikes,
//! intermittent I/O errors, etc.). It's intended for integration testing of
//! storage-heavy software like databases, loggers, and recorders.
//!
//! # Requirements
//!
//! - **Linux only** - Uses device-mapper (dm-delay, dm-flakey) and loop devices
//! - **Root privileges** - Requires CAP_SYS_ADMIN to create dm devices and mount filesystems
//!
//! # Quick Start
//!
//! ```no_run
//! use evildisk::EvilDisk;
//!
//! // Create a disk with 200ms write delay
//! let disk = EvilDisk::builder()
//!     .size_mb(512)
//!     .delay_ms(0, 200)
//!     .create()?;
//!
//! // Use it like a normal filesystem
//! std::fs::write(disk.mount_path().join("test.txt"), b"hello")?;
//!
//! // Teardown happens automatically on drop, or explicitly:
//! disk.teardown()?;
//! # Ok::<(), evildisk::Error>(())
//! ```
//!
//! # Fault Injection Behaviors
//!
//! ## Delay (dm-delay)
//!
//! Adds artificial latency to read and/or write operations:
//!
//! ```no_run
//! # use evildisk::EvilDisk;
//! let disk = EvilDisk::builder()
//!     .size_mb(256)
//!     .delay_ms(50, 200)  // 50ms read, 200ms write delay
//!     .create()?;
//! # Ok::<(), evildisk::Error>(())
//! ```
//!
//! ## Flakey (dm-flakey)
//!
//! Alternates between normal operation and returning I/O errors:
//!
//! ```no_run
//! # use evildisk::{EvilDisk, FlakeyMode};
//! let disk = EvilDisk::builder()
//!     .size_mb(256)
//!     .flakey(30, 5, FlakeyMode::Write)  // 30s up, 5s of write errors
//!     .create()?;
//! # Ok::<(), evildisk::Error>(())
//! ```
//!
//! ## Combined
//!
//! Stack both behaviors for more realistic simulation:
//!
//! ```no_run
//! # use evildisk::{EvilDisk, FlakeyMode};
//! let disk = EvilDisk::builder()
//!     .size_mb(512)
//!     .delay_ms(0, 100)                   // 100ms write delay
//!     .flakey(60, 10, FlakeyMode::Write)  // Plus periodic failures
//!     .create()?;
//! # Ok::<(), evildisk::Error>(())
//! ```
//!
//! # Architecture
//!
//! EvilDisk creates a stack of block devices:
//!
//! ```text
//! ┌─────────────────────────┐
//! │    Mount (ext4)         │  ← user writes here
//! ├─────────────────────────┤
//! │    dm-delay (optional)  │  ← adds latency
//! ├─────────────────────────┤
//! │    dm-flakey (optional) │  ← injects errors
//! ├─────────────────────────┤
//! │    Loop Device          │
//! ├─────────────────────────┤
//! │    Sparse File          │  ← backing storage
//! └─────────────────────────┘
//! ```
//!
//! This injects faults at the block layer, producing realistic behavior
//! with ext4, rename, fsync, SQLite WAL, etc.

mod builder;
mod disk;
mod error;
pub mod ops;
mod spec;

// Re-export public API
pub use builder::EvilDiskBuilder;
pub use disk::EvilDisk;
pub use error::{Error, Result};
pub use spec::{
    BehaviorSpec, DelaySpec, EvilDiskSpec, Filesystem, FlakeyMode, FlakeySpec, MountOptions,
};
