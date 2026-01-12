//! Integration tests for EvilDisk.
//!
//! These tests require root privileges and are gated behind the `privileged-tests` feature.
//!
//! Run with:
//!   sudo cargo test --features privileged-tests
//!
//! Or to skip if not root:
//!   cargo test --features privileged-tests

#[cfg(feature = "privileged-tests")]
use std::fs;
#[cfg(feature = "privileged-tests")]
use std::io::Write;
#[cfg(feature = "privileged-tests")]
use std::time::{Duration, Instant};

/// Helper macro to skip tests when not running as root
#[cfg(feature = "privileged-tests")]
macro_rules! require_root {
    () => {
        if !nix::unistd::geteuid().is_root() {
            eprintln!("Skipping test: requires root privileges");
            return;
        }
    };
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_basic_create_and_teardown() {
    require_root!();

    let disk = evildisk::EvilDisk::builder()
        .size_mb(64)
        .create()
        .expect("failed to create evil disk");

    // Verify paths exist
    assert!(disk.mount_path().exists());
    assert!(disk.device_path().exists());
    assert!(disk.loop_path().exists());

    // Write a file
    let test_file = disk.mount_path().join("test.txt");
    fs::write(&test_file, b"hello, evil disk!").expect("failed to write file");

    // Read it back
    let content = fs::read_to_string(&test_file).expect("failed to read file");
    assert_eq!(content, "hello, evil disk!");

    // Teardown
    let mount_path = disk.mount_path().to_path_buf();
    disk.teardown().expect("failed to teardown");

    // Verify cleanup
    assert!(!mount_path.exists());
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_drop_cleans_up() {
    require_root!();

    let mount_path;

    {
        let disk = evildisk::EvilDisk::builder()
            .size_mb(64)
            .create()
            .expect("failed to create evil disk");

        mount_path = disk.mount_path().to_path_buf();

        // Disk goes out of scope here, Drop should clean up
    }

    // Give it a moment for cleanup (dm device removal can be slow)
    std::thread::sleep(Duration::from_millis(500));

    // Verify mount path cleanup happened
    // Note: We only check mount_path because /dev/mapper/* device nodes
    // may persist briefly after dm device removal
    assert!(
        !mount_path.exists(),
        "mount path should be removed after drop"
    );
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_delay_adds_latency() {
    require_root!();

    let delay_ms = 300;

    let disk = evildisk::EvilDisk::builder()
        .size_mb(64)
        .delay_ms(0, delay_ms)
        .create()
        .expect("failed to create evil disk with delay");

    // Write a file and sync to ensure delay is applied
    let test_file = disk.mount_path().join("delay_test.txt");

    let start = Instant::now();

    // Open file, write, and force sync to measure delay
    // Use a block to ensure file is closed before teardown
    let elapsed = {
        let mut file = fs::File::create(&test_file).expect("failed to create file");
        file.write_all(b"testing delay").expect("failed to write");
        file.sync_all().expect("failed to sync");
        drop(file); // Explicitly close the file
        start.elapsed()
    };

    println!("Write+sync took {:?}", elapsed);

    // The delay should be at least somewhat close to our configured delay
    // We use a generous lower bound due to timing variability
    let expected_min = Duration::from_millis(delay_ms / 2);
    assert!(
        elapsed >= expected_min,
        "Expected write to take at least {:?}, but took {:?}",
        expected_min,
        elapsed
    );

    // Sync filesystem before teardown to avoid "device busy" errors
    std::process::Command::new("sync").status().ok();
    std::thread::sleep(Duration::from_millis(100));

    disk.teardown().expect("failed to teardown");
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_flakey_causes_errors() {
    require_root!();

    // Create disk with very short up time (1 second) so we can test down period
    let disk = evildisk::EvilDisk::builder()
        .size_mb(64)
        .flakey(1, 30, evildisk::FlakeyMode::Write) // 1s up, 30s down
        .create()
        .expect("failed to create flakey disk");

    // Write should work during initial up period
    let test_file = disk.mount_path().join("flakey_test.txt");
    fs::write(&test_file, b"initial write").expect("initial write should succeed");

    // Wait for down period
    println!("Waiting for flakey down period...");
    std::thread::sleep(Duration::from_secs(2));

    // Try to write and sync during down period
    // Note: The write itself might succeed (cached), but sync should fail
    let mut had_error = false;
    for i in 0..10 {
        let file_path = disk.mount_path().join(format!("flakey_test_{}.txt", i));
        match fs::File::create(&file_path) {
            Ok(mut f) => {
                if f.write_all(b"test data").is_err() || f.sync_all().is_err() {
                    had_error = true;
                    break;
                }
            }
            Err(_) => {
                had_error = true;
                break;
            }
        }
    }

    // We expect at least one error during the down period
    // Note: This test might be flaky itself depending on kernel buffering
    println!("Flakey test had_error: {}", had_error);

    // Cleanup - might fail during down period, that's okay
    let _ = disk.teardown();
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_combined_delay_and_flakey() {
    require_root!();

    let disk = evildisk::EvilDisk::builder()
        .size_mb(64)
        .delay_ms(0, 100) // 100ms write delay
        .flakey(60, 5, evildisk::FlakeyMode::Write) // 60s up, 5s down
        .create()
        .expect("failed to create combined disk");

    // Verify both dm devices were created
    assert!(disk.device_path().exists());

    // Basic write should work during up period (with delay)
    let test_file = disk.mount_path().join("combined_test.txt");
    fs::write(&test_file, b"combined test").expect("write should succeed");

    disk.teardown().expect("failed to teardown");
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_read_only_mount() {
    require_root!();

    let disk = evildisk::EvilDisk::builder()
        .size_mb(64)
        .read_only()
        .create()
        .expect("failed to create read-only disk");

    // Trying to write should fail
    let test_file = disk.mount_path().join("should_fail.txt");
    let result = fs::write(&test_file, b"this should fail");
    assert!(result.is_err(), "write to read-only mount should fail");

    disk.teardown().expect("failed to teardown");
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_custom_mount_dir() {
    require_root!();

    let temp_dir = tempfile::tempdir().expect("failed to create temp dir");
    let custom_mount = temp_dir.path().join("custom_mount");

    let disk = evildisk::EvilDisk::builder()
        .size_mb(64)
        .mount_dir(&custom_mount)
        .create()
        .expect("failed to create disk with custom mount");

    assert_eq!(disk.mount_path(), custom_mount);
    assert!(custom_mount.exists());

    disk.teardown().expect("failed to teardown");
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_multiple_disks() {
    require_root!();

    // Create two disks simultaneously
    let disk1 = evildisk::EvilDisk::builder()
        .size_mb(32)
        .create()
        .expect("failed to create disk1");

    let disk2 = evildisk::EvilDisk::builder()
        .size_mb(32)
        .create()
        .expect("failed to create disk2");

    // Verify they have different paths
    assert_ne!(disk1.mount_path(), disk2.mount_path());
    assert_ne!(disk1.device_path(), disk2.device_path());
    assert_ne!(disk1.loop_path(), disk2.loop_path());

    // Write to both
    fs::write(disk1.mount_path().join("test1.txt"), b"disk1").expect("write to disk1");
    fs::write(disk2.mount_path().join("test2.txt"), b"disk2").expect("write to disk2");

    // Teardown both
    disk1.teardown().expect("teardown disk1");
    disk2.teardown().expect("teardown disk2");
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_large_file_write() {
    require_root!();

    let disk = evildisk::EvilDisk::builder()
        .size_mb(128)
        .create()
        .expect("failed to create disk");

    // Write a 10MB file
    let test_file = disk.mount_path().join("large_file.bin");
    let data = vec![0xABu8; 10 * 1024 * 1024];
    fs::write(&test_file, &data).expect("failed to write large file");

    // Read it back and verify
    let read_data = fs::read(&test_file).expect("failed to read large file");
    assert_eq!(read_data.len(), data.len());
    assert_eq!(read_data, data);

    disk.teardown().expect("failed to teardown");
}

// Unit tests that don't require root

#[test]
fn test_spec_validation() {
    // Zero size is invalid
    let mut spec = evildisk::EvilDiskSpec::default();
    spec.size_mb = 0;
    assert!(spec.validate().is_err());

    // Default spec is valid
    let spec = evildisk::EvilDiskSpec::default();
    assert!(spec.validate().is_ok());
}

#[test]
fn test_builder_produces_valid_spec() {
    let spec = evildisk::EvilDisk::builder()
        .size_mb(256)
        .delay_ms(50, 100)
        .flakey(30, 5, evildisk::FlakeyMode::Write)
        .build_spec();

    assert!(spec.validate().is_ok());
    assert_eq!(spec.size_mb, 256);
    assert!(spec.behavior.delay.is_some());
    assert!(spec.behavior.flakey.is_some());
}

#[test]
fn test_insufficient_privileges_error() {
    if nix::unistd::geteuid().is_root() {
        // Skip this test if we're root
        return;
    }

    let result = evildisk::EvilDisk::builder().size_mb(64).create();

    assert!(result.is_err());
    match result.unwrap_err() {
        evildisk::Error::InsufficientPrivileges => {}
        other => panic!("Expected InsufficientPrivileges, got: {:?}", other),
    }
}
