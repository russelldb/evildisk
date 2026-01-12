//! EvilDisk CLI for manual experimentation.
//!
//! This binary allows creating evil disks from the command line for testing
//! and experimentation.
//!
//! # Usage
//!
//! ```bash
//! # Create a disk with 200ms write delay
//! sudo evildisk create --size 512 --delay-write-ms 200
//!
//! # Create a disk with periodic write failures
//! sudo evildisk create --size 1024 --flakey 30/5 --flakey-mode write
//!
//! # Create a disk with both delay and flakey
//! sudo evildisk create --size 512 --delay-write-ms 100 --flakey 60/10
//! ```

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::{Parser, Subcommand, ValueEnum};
use evildisk::{EvilDisk, FlakeyMode};

#[derive(Parser)]
#[command(name = "evildisk")]
#[command(
    author,
    version,
    about = "Create hostile/realistic bad disk mountpoints for testing"
)]
#[command(long_about = r#"
EvilDisk creates temporary filesystem mountpoints whose backing storage
behaves like a hostile or realistic bad disk (slow writes, latency spikes,
intermittent I/O errors, etc.).

REQUIREMENTS:
  - Linux only (uses device-mapper)
  - Root privileges (run with sudo)

EXAMPLES:
  # Create a slow disk (200ms write delay)
  sudo evildisk create --size 512 --delay-write-ms 200

  # Create a flaky disk (fails writes for 5s every 30s)
  sudo evildisk create --size 512 --flakey 30/5

  # Create a disk with both delay and failures
  sudo evildisk create --size 512 --delay-write-ms 100 --flakey 60/10 --flakey-mode write
"#)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Create an evil disk and wait for Ctrl+C
    Create {
        /// Size of the disk in megabytes
        #[arg(short, long, default_value = "512")]
        size: u64,

        /// Read delay in milliseconds
        #[arg(long, default_value = "0")]
        delay_read_ms: u64,

        /// Write delay in milliseconds
        #[arg(long, default_value = "0")]
        delay_write_ms: u64,

        /// Flakey timing as "UP/DOWN" (e.g., "30/5" for 30s up, 5s down)
        #[arg(long, value_parser = parse_flakey)]
        flakey: Option<(u64, u64)>,

        /// Which operations fail during flakey down period
        #[arg(long, default_value = "write")]
        flakey_mode: FlakeyModeArg,

        /// Directory to mount the filesystem at
        #[arg(short, long)]
        mount: Option<PathBuf>,

        /// Mount the filesystem read-only
        #[arg(long)]
        read_only: bool,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum FlakeyModeArg {
    Read,
    Write,
    ReadWrite,
}

impl From<FlakeyModeArg> for FlakeyMode {
    fn from(arg: FlakeyModeArg) -> Self {
        match arg {
            FlakeyModeArg::Read => FlakeyMode::Read,
            FlakeyModeArg::Write => FlakeyMode::Write,
            FlakeyModeArg::ReadWrite => FlakeyMode::ReadWrite,
        }
    }
}

/// Parse flakey timing string like "30/5" into (up_secs, down_secs)
fn parse_flakey(s: &str) -> Result<(u64, u64), String> {
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() != 2 {
        return Err("Expected format: UP/DOWN (e.g., 30/5)".to_string());
    }

    let up = parts[0]
        .parse::<u64>()
        .map_err(|_| format!("Invalid up time: {}", parts[0]))?;
    let down = parts[1]
        .parse::<u64>()
        .map_err(|_| format!("Invalid down time: {}", parts[1]))?;

    Ok((up, down))
}

fn main() {
    // Initialize logging
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Create {
            size,
            delay_read_ms,
            delay_write_ms,
            flakey,
            flakey_mode,
            mount,
            read_only,
        } => {
            if let Err(e) = run_create(
                size,
                delay_read_ms,
                delay_write_ms,
                flakey,
                flakey_mode,
                mount,
                read_only,
            ) {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        }
    }
}

fn run_create(
    size: u64,
    delay_read_ms: u64,
    delay_write_ms: u64,
    flakey: Option<(u64, u64)>,
    flakey_mode: FlakeyModeArg,
    mount: Option<PathBuf>,
    read_only: bool,
) -> Result<(), evildisk::Error> {
    // Build the disk
    let mut builder = EvilDisk::builder().size_mb(size);

    // Add delay if specified
    if delay_read_ms > 0 || delay_write_ms > 0 {
        builder = builder.delay_ms(delay_read_ms, delay_write_ms);
    }

    // Add flakey if specified
    if let Some((up, down)) = flakey {
        builder = builder.flakey(up, down, flakey_mode.into());
    }

    // Add mount directory if specified
    if let Some(dir) = mount {
        builder = builder.mount_dir(dir);
    }

    // Add read-only if specified
    if read_only {
        builder = builder.read_only();
    }

    // Create the disk
    println!("Creating evil disk...");
    let disk = builder.create()?;

    println!();
    println!("Evil disk created successfully!");
    println!("  Mount path:  {}", disk.mount_path().display());
    println!("  Device:      {}", disk.device_path().display());
    println!("  Loop device: {}", disk.loop_path().display());
    println!();

    // Print configuration summary
    println!("Configuration:");
    println!("  Size:        {} MB", size);
    if delay_read_ms > 0 || delay_write_ms > 0 {
        println!(
            "  Delay:       read={}ms, write={}ms",
            delay_read_ms, delay_write_ms
        );
    }
    if let Some((up, down)) = flakey {
        println!(
            "  Flakey:      {}s up, {}s down, mode={:?}",
            up, down, flakey_mode
        );
    }
    if read_only {
        println!("  Read-only:   yes");
    }
    println!();

    println!("Press Ctrl+C to teardown and exit...");
    println!();

    // Set up signal handler for clean shutdown
    let running = Arc::new(AtomicBool::new(true));
    let r = running.clone();

    ctrlc::set_handler(move || {
        println!();
        println!("Received Ctrl+C, tearing down...");
        r.store(false, Ordering::SeqCst);
    })
    .expect("Error setting Ctrl+C handler");

    // Wait for Ctrl+C
    while running.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // Teardown
    disk.teardown()?;
    println!("Teardown complete.");

    Ok(())
}
