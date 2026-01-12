# EvilDisk Design & Implementation Plan

## Overview

EvilDisk is a Rust crate for creating temporary filesystem mountpoints with simulated disk failures and latency. It uses Linux device-mapper (dm-delay, dm-flakey) to inject faults at the block layer, providing realistic behavior for testing storage-heavy applications.

---

## Architecture

### Stack Diagram

```
┌─────────────────────────┐
│      User Files         │  ← user writes here
├─────────────────────────┤
│    Mount (ext4)         │
├─────────────────────────┤
│    dm-delay (optional)  │  ← adds read/write latency
├─────────────────────────┤
│    dm-flakey (optional) │  ← injects I/O errors
├─────────────────────────┤
│    Loop Device          │
├─────────────────────────┤
│    Sparse File          │  ← backing storage
└─────────────────────────┘
```

### Why this stacking order?

- **dm-delay on top of dm-flakey**: Latency is applied first, then the request may fail. This simulates realistic behavior where a slow disk eventually returns an error.
- Both layers are optional; if only one is configured, we skip the other.

---

## Device-Mapper Implementation: Trade-off Analysis

### Option A: `devicemapper` Crate

The [`devicemapper`](https://docs.rs/devicemapper) crate (v0.34.5) provides a pure-Rust interface to device-mapper via ioctls, without shelling out to `dmsetup`.

**What the crate provides:**
- `DM` struct for communicating with device-mapper
- `DM::device_create()`, `DM::table_load()`, `DM::device_suspend()`, `DM::device_remove()`
- `FlakeyTargetParams` with `FlakeyFeatureArg` enum for dm-flakey configuration
- `Sectors` type for size calculations
- `Device` struct for major:minor numbers
- `DmName`, `DmNameBuf` for device naming

**What the crate does NOT provide:**
- No `DelayTargetParams` — dm-delay is not directly supported
- No high-level abstractions for stacking arbitrary targets

**Implications for dm-delay:**
We would need to use the low-level `DM::table_load()` API with raw table strings for dm-delay:
```rust
// dm-delay table format:
// 0 <size_sectors> delay <device> <offset> <read_delay_ms> <device> <offset> <write_delay_ms>
let table = vec![(
    0,                           // start sector
    size_sectors,                // length
    "delay".to_string(),         // target type
    format!("{} 0 {} {} 0 {}", device_path, read_ms, device_path, write_ms),
)];
dm.table_load(&dev_id, &table, DmOptions::default())?;
```

**Pros:**
- Pure Rust, no subprocess spawning
- Type-safe for dm-flakey (`FlakeyTargetParams`, `FlakeyFeatureArg`)
- Direct ioctl access, potentially faster
- Better error handling (structured `DmError`)
- No PATH or shell escaping concerns
- Easier to mock for unit testing

**Cons:**
- dm-delay requires manual table string construction (no type safety)
- Adds ~2.3-5.5MB / ~102K SLoC of dependencies
- MPL-2.0 license (compatible but different from MIT/Apache-2.0)
- Learning curve for the DM lifecycle (create → load → suspend/resume)
- Must manually manage `Device` (major:minor) numbers

**Estimated effort:** Medium — dm-flakey is well-supported, dm-delay needs raw table strings

---

### Option B: Shell Commands (`dmsetup`, `losetup`)

Use `std::process::Command` to invoke system utilities.

**Commands needed:**
```bash
# Loop device
losetup --find --show /path/to/backing.img
losetup -d /dev/loop0

# Device-mapper
dmsetup create evildisk_flakey --table "0 2097152 flakey /dev/loop0 0 30 5 1 error_writes"
dmsetup create evildisk_delay --table "0 2097152 delay /dev/mapper/evildisk_flakey 0 0 /dev/mapper/evildisk_flakey 0 200"
dmsetup remove evildisk_delay
dmsetup remove evildisk_flakey
```

**Pros:**
- Simple, well-documented, battle-tested
- Easy to debug (can reproduce commands manually)
- No additional dependencies for dm operations
- Consistent interface for both dm-delay and dm-flakey
- Familiar to ops/sysadmins

**Cons:**
- Subprocess overhead (minimal, but exists)
- Must parse stdout/stderr for errors
- Shell escaping concerns (though minimal with our controlled inputs)
- Harder to unit test without mocking `Command`
- Less type safety

**Estimated effort:** Low — straightforward implementation

---

### Recommendation

**For v1, I recommend starting with shell commands (Option B)** for these reasons:

1. **Uniform approach**: Both dm-delay and dm-flakey use the same pattern
2. **Debuggability**: Users can reproduce issues by running the same commands
3. **Faster iteration**: Less time spent learning the devicemapper crate API
4. **Spec alignment**: The spec says "commands are acceptable for v1"

**However**, the code should be structured to allow swapping to the `devicemapper` crate later:
- Abstract dm operations behind a trait
- Keep table string generation in one place
- Document the dm-delay table format

**Decision point for you:**
- If you prefer type safety and pure Rust: Choose `devicemapper` crate
- If you prefer simplicity and debuggability: Choose shell commands

---

## Module Structure

```
evildisk/
├── src/
│   ├── lib.rs           # Public API, re-exports
│   ├── error.rs         # Error types (thiserror)
│   ├── spec.rs          # EvilDiskSpec, BehaviorSpec, etc.
│   ├── builder.rs       # EvilDiskBuilder fluent API
│   ├── disk.rs          # EvilDisk struct & lifecycle
│   ├── ops/
│   │   ├── mod.rs
│   │   ├── privileges.rs # Privilege checking
│   │   ├── backing.rs    # Sparse file creation
│   │   ├── loop_dev.rs   # Loop device attach/detach
│   │   ├── dm.rs         # Device-mapper operations
│   │   └── mount.rs      # Format/mount/unmount
│   └── bin/
│       └── evildisk.rs   # CLI (optional, behind feature)
├── tests/
│   └── integration.rs    # Root-required tests
├── Cargo.toml
├── README.md
├── DESIGN.md             # This file
└── SPEC.md
```

---

## Public API Design

### Core Types

```rust
// spec.rs
pub struct EvilDiskSpec {
    pub size_mb: u64,
    pub fs: Filesystem,
    pub mount_opts: MountOptions,
    pub behavior: BehaviorSpec,
}

#[derive(Default, Clone, Copy)]
pub enum Filesystem {
    #[default]
    Ext4,
}

#[derive(Default)]
pub struct MountOptions {
    pub dir: Option<PathBuf>,  // None => tempdir
    pub read_only: bool,
}

#[derive(Default)]
pub struct BehaviorSpec {
    pub delay: Option<DelaySpec>,
    pub flakey: Option<FlakeySpec>,
}

pub struct DelaySpec {
    pub read_ms: u64,
    pub write_ms: u64,
}

pub struct FlakeySpec {
    pub up_secs: u64,
    pub down_secs: u64,
    pub mode: FlakeyMode,
}

#[derive(Default, Clone, Copy)]
pub enum FlakeyMode {
    Read,
    #[default]
    Write,
    ReadWrite,
}
```

### EvilDisk Struct

```rust
// disk.rs
pub struct EvilDisk { /* private fields */ }

impl EvilDisk {
    pub fn create(spec: EvilDiskSpec) -> Result<EvilDisk>;
    pub fn builder() -> EvilDiskBuilder;
    pub fn mount_path(&self) -> &Path;
    pub fn device_path(&self) -> &Path;
    pub fn loop_path(&self) -> &Path;
    pub fn teardown(self) -> Result<()>;
}
```

### Builder Pattern

```rust
// builder.rs
pub struct EvilDiskBuilder {
    size_mb: u64,
    fs: Filesystem,
    mount_dir: Option<PathBuf>,
    read_only: bool,
    delay: Option<DelaySpec>,
    flakey: Option<FlakeySpec>,
}

impl EvilDiskBuilder {
    pub fn new() -> Self;
    pub fn size_mb(self, size: u64) -> Self;
    pub fn delay_ms(self, read_ms: u64, write_ms: u64) -> Self;
    pub fn flakey(self, up_secs: u64, down_secs: u64, mode: FlakeyMode) -> Self;
    pub fn mount_dir(self, dir: impl Into<PathBuf>) -> Self;
    pub fn read_only(self) -> Self;
    pub fn create(self) -> Result<EvilDisk>;
}

// Usage:
// let evil = EvilDisk::builder()
//     .size_mb(512)
//     .delay_ms(0, 200)
//     .create()?;
```

---

## Internal Design

### EvilDisk Internal State

```rust
struct EvilDiskInner {
    // Resources (tracked for cleanup)
    backing_file: PathBuf,
    loop_device: PathBuf,
    dm_flakey_name: Option<String>,  // e.g., "evildisk_12345_abc_flakey"
    dm_delay_name: Option<String>,   // e.g., "evildisk_12345_abc_delay"
    mount_path: PathBuf,
    
    // The "top" device that was formatted/mounted
    top_device: PathBuf,
    
    // Track what needs cleanup
    mounted: bool,
    dm_delay_created: bool,
    dm_flakey_created: bool,
    loop_attached: bool,
}
```

### Naming Convention

- DM devices: `evildisk_{pid}_{random8chars}_{type}`
  - e.g., `evildisk_12345_a1b2c3d4_flakey`
  - e.g., `evildisk_12345_a1b2c3d4_delay`
- Mount dir: `/tmp/evildisk_{pid}_{random8chars}/`

### Creation Sequence

1. **Check privileges** — fail fast with clear error if not root
2. **Create backing file** — sparse file in /tmp
3. **Attach loop device** — `losetup --find --show <file>`
4. **Create dm-flakey** (if configured) — `dmsetup create ...`
5. **Create dm-delay** (if configured) — on top of flakey (or loop)
6. **Format** — `mkfs.ext4 <top_device>`
7. **Mount** — `mount <top_device> <mount_dir>`
8. **Return EvilDisk**

### Teardown Sequence (reverse order)

1. **Unmount** — `umount <mount_dir>`
2. **Remove dm-delay** — `dmsetup remove <delay_name>`
3. **Remove dm-flakey** — `dmsetup remove <flakey_name>`
4. **Detach loop** — `losetup -d <loop_device>`
5. **Delete backing file**
6. **Delete mount dir**

### Drop Implementation

```rust
impl Drop for EvilDisk {
    fn drop(&mut self) {
        if let Err(e) = self.teardown_inner() {
            // Log error but don't panic
            eprintln!("evildisk: teardown failed during drop: {e}");
        }
    }
}
```

---

## Device-Mapper Table Formats

### dm-delay

```
# Format: 0 <size_sectors> delay <device> <offset> <read_delay_ms> <device> <offset> <write_delay_ms>
# Example: 200ms write delay on /dev/loop0 (1GB = 2097152 sectors)
0 2097152 delay /dev/loop0 0 0 /dev/loop0 0 200
```

### dm-flakey

```
# Format: 0 <size_sectors> flakey <device> <offset> <up_secs> <down_secs> [features]
# Example: 30s up, 5s down, error on writes
0 2097152 flakey /dev/loop0 0 30 5 1 error_writes

# Features:
#   drop_writes  - silently drop writes
#   error_writes - return EIO on writes
#   error_reads  - return EIO on reads (kernel 4.15+)
```

---

## Error Handling

```rust
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("EvilDisk requires root privileges (CAP_SYS_ADMIN). Run with sudo.")]
    InsufficientPrivileges,

    #[error("Invalid specification: {0}")]
    InvalidSpec(String),

    #[error("Failed to create backing file at {path}: {source}")]
    BackingFileCreation { 
        path: PathBuf, 
        source: std::io::Error 
    },

    #[error("Failed to attach loop device for {path}: {details}")]
    LoopAttach { 
        path: PathBuf, 
        details: String 
    },

    #[error("Failed to create dm device '{name}': {details}")]
    DmCreate { 
        name: String, 
        details: String 
    },

    #[error("Failed to format {device} with ext4: {details}")]
    Format { 
        device: PathBuf, 
        details: String 
    },

    #[error("Failed to mount {device} at {mount_point}: {details}")]
    Mount { 
        device: PathBuf, 
        mount_point: PathBuf, 
        details: String 
    },

    #[error("Failed to unmount {mount_point}: {details}")]
    Unmount { 
        mount_point: PathBuf, 
        details: String 
    },

    #[error("Teardown incomplete: {0}")]
    TeardownIncomplete(String),

    #[error("Command '{cmd}' failed:\nstdout: {stdout}\nstderr: {stderr}")]
    CommandFailed { 
        cmd: String, 
        stdout: String, 
        stderr: String 
    },
}
```

---

## Dependencies

### Option A: With `devicemapper` crate

```toml
[package]
name = "evildisk"
version = "0.1.0"
edition = "2021"
description = "Create hostile/realistic bad disk mountpoints for testing"
license = "MIT OR Apache-2.0"

[dependencies]
thiserror = "1"
tempfile = "3"
rand = "0.8"
log = "0.4"
nix = { version = "0.29", features = ["fs", "mount", "user"] }
devicemapper = "0.34"

[dev-dependencies]
anyhow = "1"
env_logger = "0.11"

[features]
default = []
cli = ["dep:clap"]
privileged-tests = []

[dependencies.clap]
version = "4"
features = ["derive"]
optional = true
```

### Option B: Shell commands only

```toml
[package]
name = "evildisk"
version = "0.1.0"
edition = "2021"
description = "Create hostile/realistic bad disk mountpoints for testing"
license = "MIT OR Apache-2.0"

[dependencies]
thiserror = "1"
tempfile = "3"
rand = "0.8"
log = "0.4"
nix = { version = "0.29", features = ["fs", "mount", "user"] }

[dev-dependencies]
anyhow = "1"
env_logger = "0.11"

[features]
default = []
cli = ["dep:clap"]
privileged-tests = []

[dependencies.clap]
version = "4"
features = ["derive"]
optional = true
```

---

## CLI Design (Optional)

```
evildisk create [OPTIONS]

Options:
  --size <MB>              Disk size in MB [default: 512]
  --delay-read-ms <MS>     Read delay in milliseconds
  --delay-write-ms <MS>    Write delay in milliseconds  
  --flakey <UP/DOWN>       Flakey timing, e.g., "30/5" for 30s up, 5s down
  --flakey-mode <MODE>     read, write, or readwrite [default: write]
  --mount <PATH>           Mount directory [default: auto-generated]
  --read-only              Mount read-only
  
Example:
  sudo evildisk create --size 512 --delay-write-ms 200
  # Prints mount path, waits for Ctrl+C, then cleans up
```

---

## Implementation Plan

### Phase 1: Foundation ✅
**Files:** 5 | **Completed**

- [x] Update `Cargo.toml` with dependencies
- [x] Create `src/lib.rs` with module declarations
- [x] Create `src/error.rs` with Error enum
- [x] Create `src/spec.rs` with all spec types
- [x] Create `src/builder.rs` with EvilDiskBuilder

### Phase 2: Operations ✅
**Files:** 5 | **Completed**

- [x] Create `src/ops/mod.rs`
- [x] Create `src/ops/privileges.rs` — check for root/CAP_SYS_ADMIN
- [x] Create `src/ops/backing.rs` — create sparse files
- [x] Create `src/ops/loop_dev.rs` — attach/detach loop devices
- [x] Create `src/ops/dm.rs` — create/remove dm-delay and dm-flakey

### Phase 3: Mount & EvilDisk ✅
**Files:** 2 | **Completed**

- [x] Create `src/ops/mount.rs` — format, mount, unmount
- [x] Create `src/disk.rs` — EvilDisk struct, create(), teardown(), Drop

### Phase 4: CLI ✅
**Files:** 1 | **Completed**

- [x] Create `src/bin/evildisk.rs` — CLI binary

### Phase 5: Testing & Docs ✅
**Files:** 2 | **Completed**

- [x] Create `tests/integration.rs` — privileged tests
- [x] Create `README.md` — documentation

**Status:** All phases complete! Ready for testing on Linux.

---

## Testing Strategy

### Unit Tests (no root required)

- Spec validation (invalid size, conflicting options)
- Builder produces correct EvilDiskSpec
- DM table string generation
- Naming generation

### Integration Tests (root required, behind `privileged-tests`)

```rust
#[test]
#[cfg(feature = "privileged-tests")]
fn test_basic_create_teardown() {
    let evil = EvilDisk::builder()
        .size_mb(64)
        .create()
        .expect("create failed");
    
    std::fs::write(evil.mount_path().join("test.txt"), b"hello")
        .expect("write failed");
    
    evil.teardown().expect("teardown failed");
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_delay_adds_latency() {
    let evil = EvilDisk::builder()
        .size_mb(64)
        .delay_ms(0, 500)
        .create()
        .expect("create failed");
    
    let start = std::time::Instant::now();
    let path = evil.mount_path().join("test.txt");
    std::fs::write(&path, b"hello").unwrap();
    // Force sync to ensure write delay is observed
    let file = std::fs::File::open(&path).unwrap();
    file.sync_all().unwrap();
    let elapsed = start.elapsed();
    
    // Allow some tolerance
    assert!(elapsed.as_millis() >= 400, "expected delay, got {:?}", elapsed);
}

#[test]
#[cfg(feature = "privileged-tests")]
fn test_flakey_causes_errors() {
    let evil = EvilDisk::builder()
        .size_mb(64)
        .flakey(1, 2, FlakeyMode::Write)  // 1s up, 2s down
        .create()
        .expect("create failed");
    
    // Wait for down period
    std::thread::sleep(std::time::Duration::from_secs(2));
    
    // Attempt write during down period
    let result = std::fs::write(evil.mount_path().join("test.txt"), b"hello");
    
    // Should fail with I/O error
    assert!(result.is_err() || {
        // Or sync should fail
        let file = std::fs::File::create(evil.mount_path().join("test2.txt")).unwrap();
        file.sync_all().is_err()
    });
}
```

---

## Safety Notes (for README)

1. **Requires root** — This crate creates device-mapper devices and mounts filesystems
2. **Linux only** — Uses dm-delay, dm-flakey, loop devices
3. **Not for production** — Intended for testing environments only
4. **Cleanup on panic** — Drop attempts best-effort cleanup, but manual cleanup may be needed if the process is killed
5. **Manual cleanup** — If cleanup fails:
   ```bash
   sudo umount /tmp/evildisk_*
   sudo dmsetup remove_all  # or specifically: sudo dmsetup remove evildisk_*
   sudo losetup -D          # detach all loop devices (careful!)
   rm /tmp/evildisk_*.img
   ```

---

## Open Questions

1. **Should we support custom ext4 options?** (e.g., `-O ^has_journal` for faster tests)
2. **Should we expose raw dmsetup table for advanced users?**
3. **Should dm-delay support separate devices for read vs write?** (The kernel supports this)

---

## Acceptance Criteria

A mid-level engineer using the crate should be able to:
- Create a slow/flaky mountpoint in ~10 lines of code
- Run an integration test against the returned path
- Teardown reliably even after failures
- Understand failures from error messages without reading source

Example acceptance snippet:

```rust
#[test]
fn recorder_survives_slow_disk() -> anyhow::Result<()> {
    let evil = evildisk::EvilDisk::builder()
        .size_mb(512)
        .delay_ms(0, 250)
        .create()?;

    let p = evil.mount_path();
    std::fs::write(p.join("hello.txt"), b"hello")?;
    drop(evil); // teardown

    Ok(())
}
```
