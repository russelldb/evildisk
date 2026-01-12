//! Low-level operations for EvilDisk.
//!
//! This module contains the implementation details for:
//! - Privilege checking
//! - Backing file creation
//! - Loop device management
//! - Device-mapper operations
//! - Filesystem mounting

pub mod backing;
pub mod dm;
pub mod loop_dev;
pub mod mount;
pub mod privileges;

pub use backing::*;
pub use dm::*;
pub use loop_dev::*;
pub use mount::*;
pub use privileges::*;
