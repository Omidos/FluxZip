use clap::{Parser, Subcommand};
use fluxzip_core::{
    ArchiveEngine, ArchiveError, ArchiveFormat, CancelToken, CompressionSettings, ExtractOptions,
    OverwritePolicy, ProgressEvent, detect_format_from_path, detect_hardware,
};
use fluxzip_router::FluxZipRouter;
use serde::Serialize;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "fluxzip",
    version,
    about = "FluxZip — Parallel ZIP/Zip64 & 7-Zip archive tool"
)]
struct Cli {
    /// Emit line-delimited JSON (NDJSON) events for scripts & automation
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Create an archive from files and folders
    Compress {
        /// Input files or directories
        #[arg(required = true)]
        inputs: Vec<PathBuf>,

        /// Output archive path (format auto-detected from extension: .zip, .7z, .tar.zst, .tar.xz, .tar.gz, .tar.bz2, .tar)
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// Compression level 0 (store) through 9 (smallest)
        #[arg(long, default_value_t = 6)]
        level: u32,

        /// Worker threads (0 = all logical cores)
        #[arg(long, default_value_t = 0)]
        threads: usize,

        /// Parallel block size for ZIP (e.g. 64k, 1m, 4m)
        #[arg(long, default_value = "2m")]
        block_size: String,

        /// Split archive into volumes (e.g. 100m, 1g)
        #[arg(long)]
        volume_size: Option<String>,

        /// Encrypt archive with AES-256 (supply password via --password-stdin)
        #[arg(long)]
        encrypt: bool,

        /// Encrypt filenames/headers (.7z only)
        #[arg(long)]
        encrypt_headers: bool,

        /// Read password from standard input (first line)
        #[arg(long)]
        password_stdin: bool,

        /// Overwrite existing destination file
        #[arg(long, conflicts_with = "skip_existing")]
        overwrite: bool,

        /// Skip if destination already exists
        #[arg(long)]
        skip_existing: bool,
    },

    /// Extract files from an archive
    Extract {
        /// Archive path
        archive: PathBuf,

        /// Destination folder
        #[arg(short = 'd', long = "dest")]
        dest: PathBuf,

        /// Extract only specific paths or folders
        #[arg(long)]
        include: Vec<String>,

        /// Worker threads (0 = all logical cores)
        #[arg(long, default_value_t = 0)]
        threads: usize,

        /// Read password from standard input
        #[arg(long)]
        password_stdin: bool,

        /// Overwrite existing files
        #[arg(long, conflicts_with = "skip_existing")]
        overwrite: bool,

        /// Skip existing files
        #[arg(long)]
        skip_existing: bool,
    },

    /// List entries inside an archive
    List {
        /// Archive path
        archive: PathBuf,

        /// Read password from standard input
        #[arg(long)]
        password_stdin: bool,
    },

    /// Verify archive integrity without writing files
    Test {
        /// Archive path
        archive: PathBuf,

        /// Worker threads (0 = all logical cores)
        #[arg(long, default_value_t = 0)]
        threads: usize,

        /// Read password from standard input
        #[arg(long)]
        password_stdin: bool,
    },

    /// Show detected CPU SIMD, GPU, and backend acceleration capabilities
    Info,
}

#[derive(Serialize)]
struct JsonEvent<'a, T: Serialize> {
    event: &'a str,
    #[serde(flatten)]
    data: T,
}

#[derive(Serialize)]
struct JsonError<'a> {
    event: &'a str,
    code: &'a str,
    message: String,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    let router = FluxZipRouter::new();
    let cancel = CancelToken::new();

    match run(cli, &router, &cancel) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if json {
                let payload = JsonError {
                    event: "error",
                    code: err.code_str(),
                    message: err.to_string(),
                };
                if let Ok(line) = serde_json::to_string(&payload) {
                    println!("{line}");
                }
            } else {
                eprintln!("Error: {err}");
            }
            ExitCode::from(err.exit_code() as u8)
        }
    }
}

fn run(cli: Cli, router: &FluxZipRouter, cancel: &CancelToken) -> fluxzip_core::Result<()> {
    let json = cli.json;

    let progress_cb = move |ev: ProgressEvent| {
        if json {
            if let Ok(line) = serde_json::to_string(&JsonEvent {
                event: "progress",
                data: ev,
            }) {
                println!("{line}");
            }
        } else {
            let mb_s = ev.speed_bytes_per_sec / (1024.0 * 1024.0);
            eprint!(
                "\r[{:>5.1}%] {:>6.1} MB/s  ({})   ",
                ev.percent, mb_s, ev.engine
            );
            let _ = io::stderr().flush();
        }
    };

    match cli.command {
        Commands::Compress {
            inputs,
            output,
            level,
            threads,
            block_size,
            volume_size,
            encrypt,
            encrypt_headers,
            password_stdin,
            overwrite,
            skip_existing,
        } => {
            let format = match detect_format_from_path(&output) {
                ArchiveFormat::Unknown => ArchiveFormat::Zip,
                f => f,
            };
            let block_bytes = parse_size(&block_size)? as usize;
            let vol_bytes = match volume_size {
                Some(ref s) => Some(parse_size(s)?),
                None => None,
            };
            let password = if password_stdin {
                let password = read_password_stdin()?;
                if password.trim().is_empty() {
                    return Err(ArchiveError::PasswordRequired);
                }
                Some(password)
            } else if encrypt {
                return Err(ArchiveError::InvalidInput(
                    "Use --password-stdin to supply encryption password safely".into(),
                ));
            } else {
                None
            };

            let settings = CompressionSettings {
                format,
                level: level.min(9),
                threads,
                block_size: block_bytes,
                volume_size: vol_bytes,
                password,
                encrypt_headers,
                excluded_input: None,
                overwrite: if overwrite {
                    OverwritePolicy::Overwrite
                } else if skip_existing {
                    OverwritePolicy::Skip
                } else {
                    OverwritePolicy::Error
                },
            };

            let summary =
                router.compress(&inputs, &output, &settings, cancel, Some(&progress_cb))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&JsonEvent {
                        event: "done",
                        data: summary
                    })
                    .unwrap()
                );
            } else {
                eprintln!();
                println!(
                    "Compressed {} files ({} -> {}, {:.1}%) in {:.2}s ({:.1} MB/s) [{}]",
                    summary.files_count,
                    format_bytes(summary.input_bytes),
                    format_bytes(summary.output_bytes),
                    summary.ratio_percent,
                    summary.elapsed_ms as f64 / 1000.0,
                    summary.speed_bytes_per_sec / (1024.0 * 1024.0),
                    summary.engine,
                );
            }
        }

        Commands::Extract {
            archive,
            dest,
            include,
            threads,
            password_stdin,
            overwrite,
            skip_existing,
        } => {
            let password = if password_stdin {
                Some(read_password_stdin()?)
            } else {
                None
            };
            let opts = ExtractOptions {
                output_dir: dest,
                include,
                threads,
                password,
                overwrite: if overwrite {
                    OverwritePolicy::Overwrite
                } else if skip_existing {
                    OverwritePolicy::Skip
                } else {
                    OverwritePolicy::Error
                },
            };

            let summary = router.extract(&archive, &opts, cancel, Some(&progress_cb))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&JsonEvent {
                        event: "done",
                        data: summary
                    })
                    .unwrap()
                );
            } else {
                eprintln!();
                println!(
                    "Extracted ({}) in {:.2}s ({:.1} MB/s) [{}]",
                    format_bytes(summary.output_bytes),
                    summary.elapsed_ms as f64 / 1000.0,
                    summary.speed_bytes_per_sec / (1024.0 * 1024.0),
                    summary.engine,
                );
            }
        }

        Commands::List {
            archive,
            password_stdin,
        } => {
            let password = if password_stdin {
                Some(read_password_stdin()?)
            } else {
                None
            };
            let listing = router.list(&archive, password.as_deref())?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&JsonEvent {
                        event: "list",
                        data: listing
                    })
                    .unwrap()
                );
            } else {
                println!(
                    "{:>12}  {:>12}  {:>6}  {}",
                    "Size", "Packed", "Ratio", "Name"
                );
                println!("{}", "-".repeat(64));
                for e in &listing.entries {
                    let ratio = if e.uncompressed_size > 0 && e.compressed_size > 0 {
                        format!(
                            "{:>5.1}%",
                            e.compressed_size as f64 / e.uncompressed_size as f64 * 100.0
                        )
                    } else {
                        "     -".into()
                    };
                    println!(
                        "{:>12}  {:>12}  {}  {}",
                        format_bytes(e.uncompressed_size),
                        format_bytes(e.compressed_size),
                        ratio,
                        e.path
                    );
                }
            }
        }

        Commands::Test {
            archive,
            threads,
            password_stdin,
        } => {
            let password = if password_stdin {
                Some(read_password_stdin()?)
            } else {
                None
            };
            let summary =
                router.test(&archive, password.as_deref(), threads, cancel, Some(&progress_cb))?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&JsonEvent {
                        event: "done",
                        data: summary
                    })
                    .unwrap()
                );
            } else {
                eprintln!();
                println!(
                    "OK — verified in {:.2}s [{}]",
                    summary.elapsed_ms as f64 / 1000.0,
                    summary.engine
                );
            }
        }

        Commands::Info => {
            let hw = detect_hardware();
            if json {
                #[derive(Serialize)]
                struct InfoPayload<'a> {
                    version: &'static str,
                    has_sevenzip: bool,
                    sevenzip_path: Option<String>,
                    hardware: &'a fluxzip_core::HardwareInfo,
                }
                let payload = InfoPayload {
                    version: env!("CARGO_PKG_VERSION"),
                    has_sevenzip: router.has_sevenzip(),
                    sevenzip_path: router.sevenzip_path().map(|p| p.to_string_lossy().to_string()),
                    hardware: &hw,
                };
                println!(
                    "{}",
                    serde_json::to_string(&JsonEvent {
                        event: "info",
                        data: payload
                    })
                    .unwrap()
                );
            } else {
                println!("FluxZip v{}", env!("CARGO_PKG_VERSION"));
                println!("CPU:      {} logical cores ({})", hw.cpu_cores, hw.arch);
                println!("SIMD:     {}", hw.acceleration_summary);
                println!(
                    "GPU:      {}",
                    hw.gpu_name.as_deref().unwrap_or("not detected")
                );
                println!(
                    "CUDA:     {}  |  nvCOMP: {}",
                    if hw.cuda_available { "yes" } else { "no" },
                    if hw.nvcomp_available { "yes" } else { "no" }
                );
                println!(
                    "7-Zip:    {}",
                    router
                        .sevenzip_path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "not found".into())
                );
            }
        }
    }

    Ok(())
}

fn read_password_stdin() -> fluxzip_core::Result<String> {
    let stdin = io::stdin();
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn parse_size(raw: &str) -> fluxzip_core::Result<u64> {
    let s = raw.trim().to_ascii_lowercase();
    let (num_str, mult) = if let Some(n) = s.strip_suffix("gb").or_else(|| s.strip_suffix('g')) {
        (n, 1024 * 1024 * 1024u64)
    } else if let Some(n) = s.strip_suffix("mb").or_else(|| s.strip_suffix('m')) {
        (n, 1024 * 1024u64)
    } else if let Some(n) = s.strip_suffix("kb").or_else(|| s.strip_suffix('k')) {
        (n, 1024u64)
    } else if let Some(n) = s.strip_suffix('b') {
        (n, 1u64)
    } else {
        (s.as_str(), 1u64)
    };
    let val: u64 = num_str.trim().parse().map_err(|_| {
        ArchiveError::InvalidInput(format!("Invalid size value: {raw}"))
    })?;
    Ok(val.saturating_mul(mult))
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}
