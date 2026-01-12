# EvilDisk

Create hostile/realistic bad disk mountpoints for testing storage-heavy software.

EvilDisk creates temporary filesystem mountpoints whose backing storage behaves like a hostile or realistic bad disk (slow writes, latency spikes, intermittent I/O errors, etc.). It's intended for integration testing of databases, loggers, recorders, and other storage-heavy applications.

## Features

- **dm-delay**: Add artificial latency to read and/or write operations
- **dm-flakey**: Inject periodic I/O errors (EIO) on reads, writes, or both
- **Stackable**: Combine delay and flakey behaviors for realistic simulation
- **RAII cleanup**: Automatic teardown on drop, or explicit with error handling
- **Block-layer faults**: Realistic behavior with ext4, fsync, rename, SQLite WAL, etc.

## Requirements

- **Linux only** — Uses device-mapper (dm-delay, dm-flakey) and loop devices
- **Root privileges** — Requires CAP_SYS_ADMIN to create dm devices and mount filesystems
- **System tools** — `losetup`, `dmsetup`, `mkfs.ext4`, `mount`, `umount`

## Installation

Add to your `Cargo.toml`:

```toml
[dev-dependencies]
evildisk = "0.1"
```

For the CLI tool:

```bash
cargo install evildisk --features cli
```

## Quick Start

```rust
use evildisk::EvilDisk;

#[test]
fn test_database_survives_slow_disk() -> anyhow::Result<()> {
    // Create a disk with 200ms write delay
    let disk = EvilDisk::builder()
        .size_mb(512)
        .delay_ms(0, 200)
        .create()?;

    // Use it like a normal filesystem
    let db_path = disk.mount_path().join("test.db");
    std::fs::write(&db_path, b"test data")?;

    // Teardown happens automatically on drop
    Ok(())
}
```

## API Examples

### Basic Usage (No Faults)

Create a temporary filesystem without any fault injection:

```rust
let disk = EvilDisk::builder()
    .size_mb(256)
    .create()?;

let path = disk.mount_path();
std::fs::write(path.join("file.txt"), b"hello")?;

disk.teardown()?;  // Explicit teardown with error handling
```

### Slow Writes (dm-delay)

Simulate a slow SD card or network-attached storage:

```rust
let disk = EvilDisk::builder()
    .size_mb(512)
    .delay_ms(0, 200)  // 0ms read delay, 200ms write delay
    .create()?;
```

### Periodic I/O Errors (dm-flakey)

Simulate intermittent disk failures:

```rust
use evildisk::FlakeyMode;

let disk = EvilDisk::builder()
    .size_mb(512)
    .flakey(30, 5, FlakeyMode::Write)  // 30s normal, 5s of write errors
    .create()?;
```

### Combined Delay + Flakey

Stack both behaviors for realistic bad disk simulation:

```rust
use evildisk::FlakeyMode;

let disk = EvilDisk::builder()
    .size_mb(512)
    .delay_ms(0, 100)                    // 100ms write delay
    .flakey(60, 10, FlakeyMode::Write)   // Plus periodic failures
    .create()?;
```

### Custom Mount Directory

```rust
let disk = EvilDisk::builder()
    .size_mb(256)
    .mount_dir("/mnt/evil")
    .create()?;
```

### Read-Only Mount

```rust
let disk = EvilDisk::builder()
    .size_mb(256)
    .read_only()
    .create()?;
```

## CLI Usage

The CLI is useful for manual experimentation:

```bash
# Install
cargo install evildisk --features cli

# Create a slow disk
sudo evildisk create --size 512 --delay-write-ms 200

# Create a flaky disk
sudo evildisk create --size 512 --flakey 30/5 --flakey-mode write

# Create with both delay and flakey
sudo evildisk create --size 512 --delay-write-ms 100 --flakey 60/10

# The disk stays mounted until you press Ctrl+C
```

## Architecture

EvilDisk creates a stack of block devices:

```
┌─────────────────────────┐
│      User Files         │  ← your test writes here
├─────────────────────────┤
│    Mount (ext4)         │
├─────────────────────────┤
│    dm-delay (optional)  │  ← adds latency
├─────────────────────────┤
│    dm-flakey (optional) │  ← injects errors
├─────────────────────────┤
│    Loop Device          │
├─────────────────────────┤
│    Sparse File          │  ← backing storage (doesn't use real disk space)
└─────────────────────────┘
```

This architecture injects faults at the **block layer**, which means:

- ext4 journaling sees the delays/errors
- `fsync()` is affected
- `rename()` atomicity is tested realistically  
- SQLite WAL mode works correctly
- Your application sees realistic I/O errors

## Common Recipes

### Simulate SD Card Stalls

SD cards often have write stalls of 100-500ms:

```rust
let disk = EvilDisk::builder()
    .size_mb(256)
    .delay_ms(0, 300)  // 300ms write stalls
    .create()?;
```

### Simulate Dying Disk

Intermittent errors that get worse over time (manual adjustment):

```rust
let disk = EvilDisk::builder()
    .size_mb(512)
    .flakey(10, 2, FlakeyMode::ReadWrite)  // Errors every 10 seconds
    .create()?;
```

### Simulate Network Storage Latency

Network-attached storage with high latency:

```rust
let disk = EvilDisk::builder()
    .size_mb(1024)
    .delay_ms(50, 50)  // 50ms latency on all I/O
    .create()?;
```

### Test Database Recovery

Create errors to test crash recovery:

```rust
use evildisk::FlakeyMode;

let disk = EvilDisk::builder()
    .size_mb(512)
    .flakey(5, 1, FlakeyMode::Write)  // Brief write errors every 5s
    .create()?;

// Run your database operations...
// The database should handle EIO errors gracefully
```

## Running Tests

```bash
# Unit tests (no root required)
cargo test

# Integration tests (requires root)
sudo cargo test --features privileged-tests

# All tests
sudo cargo test --all-features
```

## Safety Notes

⚠️ **Important considerations:**

1. **Requires root** — This crate creates device-mapper devices and mounts filesystems. Only run in trusted environments.

2. **Linux only** — Uses Linux-specific features (device-mapper, loop devices).

3. **Not for production** — Intended for testing environments only.

4. **Cleanup on panic** — `Drop` attempts best-effort cleanup, but if the process is killed (SIGKILL), manual cleanup may be needed.

5. **Manual cleanup** — If cleanup fails, you can manually clean up:

   ```bash
   # Unmount any evildisk mounts
   sudo umount /tmp/evildisk_*
   
   # Remove device-mapper devices
   sudo dmsetup remove -f evildisk_*
   
   # Detach loop devices (be careful with this!)
   # First, identify which loop devices are from evildisk:
   losetup -a | grep evildisk
   # Then detach them individually:
   sudo losetup -d /dev/loopX
   
   # Remove backing files
   sudo rm /tmp/evildisk_*.img
   ```

## Error Handling

EvilDisk provides detailed error messages:

```rust
match EvilDisk::builder().size_mb(512).create() {
    Ok(disk) => { /* use disk */ }
    Err(evildisk::Error::InsufficientPrivileges) => {
        eprintln!("Run with sudo!");
    }
    Err(e) => {
        eprintln!("Failed to create evil disk: {}", e);
    }
}
```

## Testing with Lima (macOS)

Since EvilDisk requires Linux and root privileges, you can use [Lima](https://lima-vm.io/) to create a Linux VM on macOS for testing.

### Setup

1. Install Lima:
   ```bash
   brew install lima
   ```

2. Start the VM from the evildisk directory:
   ```bash
   cd /path/to/evildisk
   limactl start --name bad-disk --mount "$(pwd):w" lima/bad-disk.yaml
   ```
   
   The `--mount "$(pwd):w"` mounts the current directory at the same path, writable.
   Wait for provisioning to complete (this installs Rust and system packages).

3. Shell into the VM:
   ```bash
   limactl shell bad-disk
   ```

4. Run tests:
   ```bash
   sudo -E ~/.cargo/bin/cargo test --features privileged-tests
   ```

### VM Management

```bash
# Stop the VM
limactl stop bad-disk

# Start an existing VM
limactl start bad-disk

# Delete the VM completely
limactl delete bad-disk

# List VMs
limactl list
```

### Troubleshooting

If device-mapper modules aren't loaded:
```bash
sudo modprobe dm_delay
sudo modprobe dm_flakey
```

If cargo isn't found after provisioning:
```bash
source ~/.cargo/env
```

If the mount isn't working, recreate the VM:
```bash
limactl delete bad-disk --force
cd /path/to/evildisk
limactl start --name bad-disk --mount "$(pwd):w" lima/bad-disk.yaml
```

## License

MIT OR Apache-2.0

## Contributing

Contributions welcome! Please ensure tests pass:

```bash
cargo test
cargo clippy
cargo fmt --check
```

For privileged tests, run in a VM or container where you have root access.