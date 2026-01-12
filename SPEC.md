EvilDisk crate brief/spec (Rust, Linux)

Goal

Build a Rust crate named evildisk that creates a temporary filesystem mountpoint whose backing storage behaves like a hostile/realistic bad disk (slow writes, latency spikes, intermittent I/O errors, disk-full, read-only, etc.). The crate is intended for integration testing of storage-heavy software (databases, loggers, recorders) and must be usable without any project-specific context.

The crate should provide:
	•	A simple, ergonomic API to declare disk behaviour (latency, error windows, stall spikes).
	•	A way to mount the disk and return a PathBuf users can write to.
	•	A way to teardown reliably (unmount, remove dm device, detach loop, delete files).
	•	Optional: a small CLI for manual experimentation.

Linux is assumed. Root privileges are acceptable (documented clearly). The crate should fail fast with actionable errors if not privileged.

⸻

Non-goals (v1)
	•	Cross-platform support.
	•	Perfect abstraction over all possible device-mapper targets.
	•	Supporting non-ext4 filesystems (ext4 is fine for v1).
	•	Running in unprivileged CI (can add “fake FS wrapper” later; not required for v1).

⸻

High-level design

Approach

Create a filesystem by:
	1.	Create a file-backed “disk image” (sparse file)
	2.	Attach it as a loop device
	3.	Create a device-mapper device on top of it configured with:
	•	dm-delay (latency)
	•	dm-flakey (intermittent failures) or equivalent behavior via dm targets
	4.	Format the dm device with ext4
	5.	Mount it to a temporary directory
	6.	Return that directory path to the caller

On drop/teardown:
	•	unmount
	•	remove dm device
	•	detach loop device
	•	delete the backing file + mount dir

Why device-mapper

This injects faults at the block-layer, producing realistic behaviour with ext4 + rename + fsync + SQLite WAL etc.

⸻

Public API requirements

Core types

```Rust
pub struct EvilDisk { /* opaque */ }

pub struct EvilDiskSpec {
    pub size_mb: u64,
    pub fs: Filesystem,             // default: ext4
    pub mount_opts: MountOptions,    // default: sensible
    pub behavior: BehaviorSpec,      // declared faults
}

pub enum Filesystem { Ext4 }

pub struct MountOptions {
    pub dir: Option<PathBuf>,        // if None => tempdir
    pub read_only: bool,             // default false
}

pub struct BehaviorSpec {
    pub delay: Option<DelaySpec>,
    pub flakey: Option<FlakeySpec>,
    pub schedule: Option<ScheduleSpec>, // optional for v1 (see below)
}

pub struct DelaySpec {
    pub read_ms: u64,
    pub write_ms: u64,
}

pub struct FlakeySpec {
    // flakey “up/down” windows; during down => errors
    pub up_secs: u64,
    pub down_secs: u64,
    pub mode: FlakeyMode,            // Read, Write, Both
}

pub enum FlakeyMode { Read, Write, ReadWrite }
```

Construction / lifecycle

```Rust
impl EvilDisk {
    pub fn create(spec: EvilDiskSpec) -> Result<EvilDisk>;
    pub fn mount_path(&self) -> &Path;
    pub fn device_path(&self) -> &Path;     // /dev/mapper/...
    pub fn loop_path(&self) -> &Path;       // /dev/loop...
    pub fn teardown(self) -> Result<()>;
}

```

Ergonomic builder (preferred)

Provide a builder so users can write:

```Rust
let evil = EvilDisk::builder()
    .size_mb(1024)
    .delay_ms(0, 200)
    .flakey(30, 5, FlakeyMode::Write)
    .create()?;
let path = evil.mount_path();
```

RAII
	•	Drop should attempt teardown best-effort.
	•	teardown() should be explicit and return errors; Drop should log errors (or store them; don’t panic).

⸻

Behaviour declaration & composition

v1 composition rules

Support:
	•	no faults (just a temp FS)
	•	delay only
	•	flakey only
	•	delay + flakey stacked (preferred)

Implementation may stack as:
	•	dm-delay over dm-flakey over loop
or vice versa — but document which is used.

Optional v1.1: schedule / runtime mutation

Nice-to-have (not required v1):
	•	Change behaviour while mounted (e.g., “normal for 10s then stall for 2s”).
This would require dm table reloads. If implemented, expose:

impl EvilDisk {
    pub fn set_behavior(&self, behavior: BehaviorSpec) -> Result<()>;
}


⸻

CLI (optional but useful)

Binary evildisk (behind cli feature is fine):

Examples:
	•	evildisk create --size 512 --delay-write-ms 200 --mount /mnt/evil
	•	evildisk create --size 1024 --flakey-write 30/5
	•	prints mount path and blocks until Ctrl+C, then cleans up

⸻

Implementation requirements

Privileges
	•	Requires root or CAP_SYS_ADMIN + device-mapper permissions.
	•	On start, detect permissions and return a clear error:
	•	“EvilDisk requires root (CAP_SYS_ADMIN) to create dm devices; run with sudo.”

External dependencies

Prefer minimal external commands:
	•	mkfs.ext4 (required)
	•	mount / umount (or use nix mount syscalls; either is acceptable)
	•	loop device setup can be via:
	•	losetup command, or
	•	ioctl via Rust (either acceptable; command is fine for v1)

Device-mapper should be controlled via:
	•	devicemapper-rs (preferred)

Robust teardown

Teardown order matters:
	1.	umount(mount_dir)
	2.	remove dm device
	3.	detach loop device
	4.	delete backing image file
	5.	delete mount dir

All intermediate artifacts must be tracked so teardown is correct even if create fails halfway.

Naming
	•	dm name should be unique (e.g. evildisk_<pid>_<rand>).
	•	mount dir should be unique.

Logging / errors
	•	Use thiserror for structured errors.
	•	Include context for commands and syscalls (stderr/stdout).
	•	Avoid panics.

⸻

Test plan for EvilDisk crate itself

Unit tests (non-root)
	•	Spec/builder validation
	•	command/table string generation (if applicable)
	•	teardown ordering logic (using mocks)

Root-required integration tests (feature gated)

Behind --features privileged-tests:
	•	create + mount + write file + teardown
	•	delay-only: measure that writes are delayed (coarse check)
	•	flakey-only: verify EIO occurs during down window (coarse check)
	•	delay+flakey: verify both take effect

Tests should skip with a clear message if not running as root.

⸻

Documentation requirements

Provide README with:
	1.	What EvilDisk is and what it simulates
	2.	Required privileges and Linux assumptions
	3.	API examples (builder + RAII)
	4.	Common recipes:
	•	“slow writes”
	•	“periodic EIO”
	•	“simulate SD card stalls”
	5.	Safety notes:
	•	uses device-mapper and mounts filesystems
	•	do not run on production machines without understanding

⸻

Deliverables
	•	evildisk crate with public API described above
	•	Optional evildisk CLI
	•	README + rustdoc examples
	•	Integration tests behind feature flag

⸻

Acceptance criteria

A mid-level engineer using the crate should be able to:
	•	create a slow/flaky mountpoint in ~10 lines of code
	•	run an integration test against the returned path
	•	teardown reliably even after failures
	•	understand failures from error messages without reading source

Example acceptance snippet:

```Rust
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

⸻
