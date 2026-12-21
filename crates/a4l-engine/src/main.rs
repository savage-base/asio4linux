//! `a4l-engine` command line entry point: foreground daemon plus a small
//! control CLI for diagnostics and scripting.

use a4l_engine::client::Client;
use a4l_engine::config::EngineConfig;
use a4l_engine::daemon::Daemon;
use a4l_engine::protocol::{methods, RpcError};
use a4l_engine::{dbus, paths, server};
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "a4l-engine", version, about = "ASIO4LINUX professional low-latency Linux audio engine")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run the engine daemon in the foreground (default)
    Daemon,
    /// List discovered audio devices (via the running daemon)
    Devices,
    /// Show current engine status
    Status,
    /// Start the audio engine with the current configuration
    Start,
    /// Stop the audio engine
    Stop,
    /// Validate and apply a TOML configuration file
    Configure {
        /// Path to a TOML configuration file
        file: PathBuf,
    },
    /// List XRUN / dropout history
    Xruns,
    /// List profiles
    Profiles,
    /// Apply a profile by id (e.g. builtin:dj-studio)
    ProfileApply {
        id: String,
        /// Do not start the engine after applying
        #[arg(long)]
        no_start: bool,
    },
    /// Print an optimisation audit (and optionally apply a safe action)
    Audit {
        /// Apply a supported user-level action, e.g. pipewire_clock
        #[arg(long)]
        apply: Option<String>,
    },
    /// Generate and export a diagnostic report
    Diagnostics {
        /// Write the report to this path instead of the default exports directory
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Print the host and audio stack overview
    Overview,
    /// Send a raw JSON-RPC request: a4l-engine rpc engine.status '{}'
    Rpc { method: String, #[arg(default_value = "{}")] params: String },
    /// Print version and build information
    Version,
}

fn print_json<T: serde::Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(s) => println!("{s}"),
        Err(e) => eprintln!("could not format output: {e}"),
    }
}

fn rpc_fail(e: RpcError) -> ! {
    eprintln!("error [{}]: {}", e.code, e.message);
    if let Some(data) = e.data {
        print_json(&data);
    }
    std::process::exit(1);
}

fn client_cmd(command: Commands) {
    let client = Client::new();
    match command {
        Commands::Daemon => unreachable!(),
        Commands::Devices => match client.request(methods::DEVICES_LIST, json!({})) {
            Ok(v) => {
                let s = serde_json::to_string_pretty(&v).unwrap_or_default();
                println!("{s}");
            }
            Err(e) => rpc_fail(e),
        },
        Commands::Status => match client.request(methods::ENGINE_STATUS, json!({})) {
            Ok(v) => {
                println!(
                    "Engine: {} · Backend: {} · Rate: {} Hz · Buffer: {} frames · Health: {}",
                    v.get("status").and_then(|x| x.as_str()).unwrap_or("?"),
                    v.get("backend").and_then(|x| x.as_str()).unwrap_or("—"),
                    v.get("sample_rate").and_then(|x| x.as_u64()).map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                    v.get("buffer_frames").and_then(|x| x.as_u64()).map(|n| n.to_string()).unwrap_or_else(|| "—".into()),
                    v.get("health").and_then(|x| x.as_str()).unwrap_or("?"),
                );
                println!(
                    "Estimate round trip: {:.2} ms · Reported in/out: {} / {} ms · XRUNs: {} · Dropouts: {} · DSP load: {:.2}%",
                    v.get("estimated_roundtrip_latency_ms").and_then(|x| x.as_f64()).unwrap_or(0.0),
                    v.get("reported_input_latency_ms").and_then(|x| x.as_f64()).map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
                    v.get("reported_output_latency_ms").and_then(|x| x.as_f64()).map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
                    v.get("xruns").and_then(|x| x.as_u64()).unwrap_or(0),
                    v.get("dropouts").and_then(|x| x.as_u64()).unwrap_or(0),
                    v.get("dsp_load_percent").and_then(|x| x.as_f64()).unwrap_or(0.0),
                );
                if let Some(err) = v.get("last_error").and_then(|x| x.as_str()) {
                    println!("Last error: {err}");
                }
                for w in v.get("warnings").and_then(|x| x.as_array()).into_iter().flatten() {
                    if let Some(w) = w.as_str() {
                        println!("Warning: {w}");
                    }
                }
            }
            Err(e) => rpc_fail(e),
        },
        Commands::Start => match client.request(methods::ENGINE_START, json!({})) {
            Ok(v) => println!("Engine start requested. Status: {}", v.get("status").and_then(|x| x.as_str()).unwrap_or("?")),
            Err(e) => rpc_fail(e),
        },
        Commands::Stop => match client.request(methods::ENGINE_STOP, json!({})) {
            Ok(v) => println!("Engine stopped. Status: {}", v.get("status").and_then(|x| x.as_str()).unwrap_or("?")),
            Err(e) => rpc_fail(e),
        },
        Commands::Configure { file } => {
            let text = std::fs::read_to_string(&file).unwrap_or_else(|e| {
                eprintln!("cannot read {}: {e}", file.display());
                std::process::exit(1);
            });
            let config: EngineConfig = toml::from_str(&text).unwrap_or_else(|e| {
                eprintln!("invalid configuration TOML: {e}");
                std::process::exit(1);
            });
            match client.request(methods::ENGINE_CONFIGURE, json!({ "config": config })) {
                Ok(v) => println!("Configuration applied. Engine status: {}", v.pointer("/telemetry/status").and_then(|x| x.as_str()).unwrap_or("?")),
                Err(e) => rpc_fail(e),
            }
        }
        Commands::Xruns => match client.request(methods::ENGINE_XRUNS, json!({})) {
            Ok(Value::Array(items)) => {
                if items.is_empty() {
                    println!("No XRUNs or dropouts recorded.");
                }
                for e in items {
                    println!(
                        "#{} {} [{}] {}: {}",
                        e.get("seq").and_then(|x| x.as_u64()).unwrap_or(0),
                        e.get("timestamp").and_then(|x| x.as_str()).unwrap_or(""),
                        e.get("kind").and_then(|x| x.as_str()).unwrap_or(""),
                        e.get("device_name").and_then(|x| x.as_str()).unwrap_or("engine"),
                        e.get("message").and_then(|x| x.as_str()).unwrap_or("")
                    );
                }
            }
            Ok(v) => print_json(&v),
            Err(e) => rpc_fail(e),
        },
        Commands::Profiles => match client.request(methods::PROFILES_LIST, json!({})) {
            Ok(Value::Array(items)) => {
                for p in items {
                    println!(
                        "{} {} — {}",
                        if p.get("builtin").and_then(|x| x.as_bool()).unwrap_or(false) { "[builtin]" } else { "[custom] " },
                        p.get("id").and_then(|x| x.as_str()).unwrap_or(""),
                        p.get("name").and_then(|x| x.as_str()).unwrap_or("")
                    );
                }
            }
            Ok(v) => print_json(&v),
            Err(e) => rpc_fail(e),
        },
        Commands::ProfileApply { id, no_start } => {
            match client.request(methods::PROFILES_APPLY, json!({ "id": id, "start": !no_start })) {
                Ok(v) => println!(
                    "Applied '{}'. Engine status: {}",
                    v.pointer("/profile/name").and_then(|x| x.as_str()).unwrap_or(&id),
                    v.pointer("/telemetry/status").and_then(|x| x.as_str()).unwrap_or("?")
                ),
                Err(e) => rpc_fail(e),
            }
        }
        Commands::Audit { apply } => {
            if let Some(action) = apply {
                match client.request(methods::AUDIT_APPLY, json!({ "action": action })) {
                    Ok(v) => {
                        println!("{}", v.get("message").and_then(|x| x.as_str()).unwrap_or(""));
                        if !v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) {
                            std::process::exit(1);
                        }
                    }
                    Err(e) => rpc_fail(e),
                }
            }
            match client.request(methods::AUDIT_RUN, json!({})) {
                Ok(v) => {
                    println!("Optimisation score: {}/100 — {}", v.get("score").and_then(|x| x.as_u64()).unwrap_or(0), v.get("summary").and_then(|x| x.as_str()).unwrap_or(""));
                    for c in v.get("checks").and_then(|x| x.as_array()).into_iter().flatten() {
                        println!(
                            "  [{}] {}: {}",
                            c.get("status").and_then(|x| x.as_str()).unwrap_or("?").to_uppercase(),
                            c.get("title").and_then(|x| x.as_str()).unwrap_or(""),
                            c.get("detail").and_then(|x| x.as_str()).unwrap_or("")
                        );
                        if let Some(cmd) = c.get("command").and_then(|x| x.as_str()) {
                            println!("        suggested command: {cmd}");
                        }
                    }
                }
                Err(e) => rpc_fail(e),
            }
        }
        Commands::Diagnostics { output } => {
            let params = match output {
                Some(p) => json!({ "path": p.to_string_lossy() }),
                None => json!({}),
            };
            match client.request(methods::DIAGNOSTICS_EXPORT, params) {
                Ok(v) => {
                    println!("Diagnostic report written to {}", v.get("path").and_then(|x| x.as_str()).unwrap_or("?"));
                }
                Err(e) => rpc_fail(e),
            }
        }
        Commands::Overview => match client.request(methods::SYSTEM_OVERVIEW, json!({})) {
            Ok(v) => print_json(&v),
            Err(e) => rpc_fail(e),
        },
        Commands::Rpc { method, params } => {
            let params: Value = serde_json::from_str(&params).unwrap_or_else(|e| {
                eprintln!("invalid params JSON: {e}");
                std::process::exit(1);
            });
            match client.request(&method, params) {
                Ok(v) => print_json(&v),
                Err(e) => rpc_fail(e),
            }
        }
        Commands::Version => {
            println!("{} {}", a4l_core::APP_NAME, a4l_core::APP_VERSION);
            println!("Protocol version: {}", a4l_core::PROTOCOL_VERSION);
            println!("Socket: {}", paths::socket_path().display());
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

async fn run_daemon() -> Result<(), String> {
    let daemon = Daemon::new()?;
    eprintln!(
        "a4l-engine {} starting (pid {}), socket {}",
        a4l_core::APP_VERSION,
        std::process::id(),
        paths::socket_path().display()
    );
    daemon.spawn_supervisor();
    let dbus_daemon = daemon.clone();
    tokio::spawn(async move { dbus::run(dbus_daemon).await });
    let server_daemon = daemon.clone();
    let mut server_handle = tokio::spawn(async move { server::run_server(server_daemon).await });
    tokio::select! {
        _ = shutdown_signal() => {
            eprintln!("a4l-engine: shutdown requested");
        }
        res = &mut server_handle => {
            match res {
                Ok(Err(e)) => eprintln!("a4l-engine: control server failed: {e}"),
                _ => eprintln!("a4l-engine: control server stopped"),
            }
        }
    }
    daemon.shutting_down();
    let _ = daemon.handle_rpc(methods::PING, json!({}));
    daemon.engine.shutdown();
    server_handle.abort();
    let sock = paths::socket_path();
    let _ = std::fs::remove_file(&sock);
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        None | Some(Commands::Daemon) => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("a4l-daemon")
                .build()
                .expect("failed to build Tokio runtime");
            if let Err(e) = rt.block_on(run_daemon()) {
                eprintln!("a4l-engine: {e}");
                std::process::exit(1);
            }
        }
        Some(cmd) => client_cmd(cmd),
    }
}
