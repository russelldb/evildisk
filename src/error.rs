//! Error types for EvilDisk operations.

use std::path::PathBuf;

/// The main error type for EvilDisk operations.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Insufficient privileges to perform device-mapper operations.
    #[error("EvilDisk requires root privileges (CAP_SYS_ADMIN). Run with sudo.")]
    InsufficientPrivileges,

    /// Invalid specification provided to the builder.
    #[error("Invalid specification: {0}")]
    InvalidSpec(String),

    /// Failed to create the backing file for the disk image.
    #[error("Failed to create backing file at {path}: {source}")]
    BackingFileCreation {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// Failed to set the size of the backing file.
    #[error("Failed to set backing file size to {size_bytes} bytes at {path}: {source}")]
    BackingFileResize {
        path: PathBuf,
        size_bytes: u64,
        #[source]
        source: std::io::Error,
    },

    /// Failed to attach a loop device.
    #[error("Failed to attach loop device for {path}: {details}")]
    LoopAttach { path: PathBuf, details: String },

    /// Failed to detach a loop device.
    #[error("Failed to detach loop device {device}: {details}")]
    LoopDetach { device: PathBuf, details: String },

    /// Failed to create a device-mapper device.
    #[error("Failed to create dm device '{name}': {details}")]
    DmCreate { name: String, details: String },

    /// Failed to remove a device-mapper device.
    #[error("Failed to remove dm device '{name}': {details}")]
    DmRemove { name: String, details: String },

    /// Failed to format the device with a filesystem.
    #[error("Failed to format {device} with {fs}: {details}")]
    Format {
        device: PathBuf,
        fs: String,
        details: String,
    },

    /// Failed to mount the device.
    #[error("Failed to mount {device} at {mount_point}: {details}")]
    Mount {
        device: PathBuf,
        mount_point: PathBuf,
        details: String,
    },

    /// Failed to unmount the filesystem.
    #[error("Failed to unmount {mount_point}: {details}")]
    Unmount {
        mount_point: PathBuf,
        details: String,
    },

    /// Failed to create the mount directory.
    #[error("Failed to create mount directory {path}: {source}")]
    MountDirCreation {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// Failed to remove the mount directory.
    #[error("Failed to remove mount directory {path}: {source}")]
    MountDirRemoval {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// Failed to remove the backing file.
    #[error("Failed to remove backing file {path}: {source}")]
    BackingFileRemoval {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// Teardown was incomplete; some resources may still exist.
    #[error("Teardown incomplete: {0}")]
    TeardownIncomplete(String),

    /// A shell command failed.
    #[error(
        "Command '{cmd}' failed with exit code {exit_code:?}:\nstdout: {stdout}\nstderr: {stderr}"
    )]
    CommandFailed {
        cmd: String,
        exit_code: Option<i32>,
        stdout: String,
        stderr: String,
    },

    /// An I/O error occurred.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// A specialized Result type for EvilDisk operations.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_error_display() {
        let err = Error::InsufficientPrivileges;
        assert!(err.to_string().contains("root privileges"));

        let err = Error::InvalidSpec("size must be positive".to_string());
        assert!(err.to_string().contains("size must be positive"));

        let err = Error::CommandFailed {
            cmd: "losetup".to_string(),
            exit_code: Some(1),
            stdout: "".to_string(),
            stderr: "no available loop device".to_string(),
        };
        assert!(err.to_string().contains("losetup"));
        assert!(err.to_string().contains("no available loop device"));
    }
}
