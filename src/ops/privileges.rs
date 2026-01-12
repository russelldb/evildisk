//! Privilege checking for EvilDisk operations.
//!
//! EvilDisk requires root privileges (or CAP_SYS_ADMIN) to create
//! device-mapper devices and mount filesystems.

use crate::error::{Error, Result};

/// Check if the current process has sufficient privileges to run EvilDisk.
///
/// EvilDisk requires root privileges to:
/// - Create and configure device-mapper devices
/// - Attach loop devices
/// - Mount filesystems
///
/// # Errors
///
/// Returns `Error::InsufficientPrivileges` if the current user is not root.
pub fn check_privileges() -> Result<()> {
    // Check effective UID - we need to be running as root
    let euid = nix::unistd::geteuid();

    if !euid.is_root() {
        return Err(Error::InsufficientPrivileges);
    }

    Ok(())
}

/// Returns true if the current process has root privileges.
pub fn is_root() -> bool {
    nix::unistd::geteuid().is_root()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_root_returns_bool() {
        // This test just verifies the function runs without panicking
        // The actual value depends on how tests are run
        let _ = is_root();
    }

    #[test]
    fn test_check_privileges_returns_result() {
        // This test verifies the function returns a proper Result
        let result = check_privileges();

        // If we're not root, we expect an error
        if !is_root() {
            assert!(result.is_err());
            match result.unwrap_err() {
                Error::InsufficientPrivileges => {}
                other => panic!("Expected InsufficientPrivileges, got {:?}", other),
            }
        } else {
            assert!(result.is_ok());
        }
    }
}
