//! Backing file operations for creating sparse disk images.
//!
//! This module handles creation and deletion of the sparse file that
//! serves as the underlying storage for the evil disk.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

/// Create a sparse backing file of the specified size.
///
/// A sparse file is created, meaning it doesn't actually consume disk space
/// until data is written to it. This allows creating large virtual disks
/// without using much actual storage.
///
/// # Arguments
///
/// * `path` - The path where the backing file should be created
/// * `size_bytes` - The size of the file in bytes
///
/// # Returns
///
/// The path to the created file on success.
pub fn create_backing_file(path: &Path, size_bytes: u64) -> Result<PathBuf> {
    log::debug!(
        "Creating sparse backing file at {:?} with size {} bytes",
        path,
        size_bytes
    );

    // Create the file
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600) // Owner read/write only
        .open(path)
        .map_err(|e| Error::BackingFileCreation {
            path: path.to_path_buf(),
            source: e,
        })?;

    // Set the file size (creates a sparse file)
    file.set_len(size_bytes)
        .map_err(|e| Error::BackingFileResize {
            path: path.to_path_buf(),
            size_bytes,
            source: e,
        })?;

    log::info!("Created sparse backing file: {:?}", path);
    Ok(path.to_path_buf())
}

/// Remove a backing file.
///
/// # Arguments
///
/// * `path` - The path to the backing file to remove
pub fn remove_backing_file(path: &Path) -> Result<()> {
    log::debug!("Removing backing file: {:?}", path);

    fs::remove_file(path).map_err(|e| Error::BackingFileRemoval {
        path: path.to_path_buf(),
        source: e,
    })?;

    log::info!("Removed backing file: {:?}", path);
    Ok(())
}

/// Generate a unique backing file path.
///
/// Creates a path in the system temp directory with a unique name based on
/// the process ID and a random suffix.
///
/// # Arguments
///
/// * `unique_id` - A unique identifier to include in the filename
pub fn generate_backing_file_path(unique_id: &str) -> PathBuf {
    let filename = format!("evildisk_{}.img", unique_id);
    std::env::temp_dir().join(filename)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Read;

    #[test]
    fn test_generate_backing_file_path() {
        let path = generate_backing_file_path("12345_abcd");
        assert!(path.to_string_lossy().contains("evildisk_12345_abcd.img"));
    }

    #[test]
    fn test_create_and_remove_backing_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("test.img");
        let size: u64 = 1024 * 1024; // 1 MB

        // Create
        let created_path = create_backing_file(&path, size).unwrap();
        assert_eq!(created_path, path);
        assert!(path.exists());

        // Check metadata
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.len(), size);

        // Remove
        remove_backing_file(&path).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn test_create_backing_file_already_exists() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("test.img");

        // Create first file
        create_backing_file(&path, 1024).unwrap();

        // Try to create again - should fail
        let result = create_backing_file(&path, 1024);
        assert!(result.is_err());
    }

    #[test]
    fn test_sparse_file_is_sparse() {
        // This test verifies that the file is actually sparse
        // by checking that reading from it returns zeros
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().join("sparse.img");
        let size: u64 = 1024 * 1024; // 1 MB

        create_backing_file(&path, size).unwrap();

        let mut file = File::open(&path).unwrap();
        let mut buffer = [0u8; 1024];
        file.read_exact(&mut buffer).unwrap();

        // All bytes should be zero
        assert!(buffer.iter().all(|&b| b == 0));

        remove_backing_file(&path).unwrap();
    }
}
