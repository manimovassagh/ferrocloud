//! ferrocloud, the program: `ferrocloud start` on a computer, plain
//! `ferrocloud` in a container, and a few commands that ask a running
//! one things.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use ferrocloud::DEFAULT_PORT;
use ferrocloud::local;
use ferrocloud::server::{App, serve};
use ferrocloud::service::Registry;
use ferrocloud::store::Store;

const USAGE: &str = "\
ferrocloud: a local emulator of AWS's APIs

Usage: ferrocloud [COMMAND] [OPTIONS]

Commands:
  start     Run it on this computer and open the console in the browser.
            Listens on 127.0.0.1 and keeps data between runs
  status    Say whether it's running, and where
  open      Open the running one's console in the browser
  reset     Delete everything the running one holds
  (none)    Run it for a container: listens on 0.0.0.0, keeps data only
            with --data

Options:
  --port <PORT>   The port [default: 4566] [env: FERROCLOUD_PORT]
  --host <ADDR>   The address to listen on [default: 127.0.0.1 for start,
                  0.0.0.0 otherwise]
  --data <DIR>    Keep data in this folder [env: FERROCLOUD_DATA]
                  [default for start: the system's app data folder]
  --ephemeral     Keep data in memory only, gone when it stops
  --no-open       With start: don't open the browser
                  [env: FERROCLOUD_NO_BROWSER]
  --check         Exit 0 if one is running on the port, 1 if not: a
                  container health check that needs no other tool
  -V, --version   Print the version
  -h, --help      Print this help
";

#[derive(Clone, Copy, PartialEq)]
enum Command {
    /// For a container: what the image runs.
    Serve,
    Start,
    Status,
    Open,
    Reset,
    Check,
}

struct Options {
    command: Command,
    port: u16,
    host: Option<IpAddr>,
    data: Option<PathBuf>,
    ephemeral: bool,
    open: bool,
}

fn options() -> Result<Option<Options>, String> {
    let mut port = match std::env::var("FERROCLOUD_PORT") {
        Ok(port) => port
            .parse()
            .map_err(|_| format!("FERROCLOUD_PORT isn't a port: {port}"))?,
        Err(_) => DEFAULT_PORT,
    };
    let mut command = Command::Serve;
    let mut host = None;
    let mut data = std::env::var_os("FERROCLOUD_DATA").map(PathBuf::from);
    let mut ephemeral = false;
    let mut open = true;
    let mut args = std::env::args().skip(1).peekable();
    if let Some(first) = args.peek() {
        let named = match first.as_str() {
            "start" => Some(Command::Start),
            "status" => Some(Command::Status),
            "open" => Some(Command::Open),
            "reset" => Some(Command::Reset),
            "help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            _ => None,
        };
        if let Some(named) = named {
            command = named;
            args.next();
        }
    }
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--port" => {
                let v = value("--port")?;
                port = v.parse().map_err(|_| format!("--port isn't a port: {v}"))?;
            }
            "--host" => {
                let v = value("--host")?;
                host = Some(
                    v.parse()
                        .map_err(|_| format!("--host isn't an address: {v}"))?,
                );
            }
            "--data" => data = Some(PathBuf::from(value("--data")?)),
            "--ephemeral" => ephemeral = true,
            "--no-open" => open = false,
            "--check" => command = Command::Check,
            "-V" | "--version" => {
                println!("ferrocloud {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(None);
            }
            other => return Err(format!("unknown option: {other}\n\n{USAGE}")),
        }
    }
    Ok(Some(Options {
        command,
        port,
        host,
        data,
        ephemeral,
        open,
    }))
}

/// Completes when the program is asked to stop: Ctrl-C, or a container
/// being stopped.
async fn stopped() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("a signal handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// Opens the console, or says where it is when there's no browser here.
fn open_console(port: u16) {
    let url = local::console_url(port);
    if !local::can_open_browser() {
        return;
    }
    if let Err(e) = local::open_browser(&url) {
        eprintln!("ferrocloud: {e}; the console is at {url}");
    }
}

/// What to tell people once it's running on this computer.
fn welcome(port: u16, data: Option<&std::path::Path>) {
    let endpoint = local::endpoint(port);
    let data = match data {
        Some(dir) => dir.display().to_string(),
        None => "in memory, gone when it stops".to_string(),
    };
    println!(
        "\
ferrocloud {version} is running

  Endpoint  {endpoint}
  Console   {console}
  Data      {data}

Point the AWS CLI, the SDKs and Terraform at it:

  export AWS_ENDPOINT_URL={endpoint}
  export AWS_ACCESS_KEY_ID=test AWS_SECRET_ACCESS_KEY=test AWS_REGION=us-east-1

Press Ctrl-C to stop.",
        version = env!("CARGO_PKG_VERSION"),
        console = local::console_url(port),
    );
}

async fn run(options: Options) -> ExitCode {
    let start = options.command == Command::Start;
    if start && let Some(version) = local::running_version(options.port) {
        println!(
            "ferrocloud {version} is already running at {}",
            local::endpoint(options.port)
        );
        if options.open {
            open_console(options.port);
        }
        return ExitCode::SUCCESS;
    }
    let data = match (options.ephemeral, options.data, start) {
        (true, _, _) => None,
        (false, Some(dir), _) => Some(dir),
        (false, None, true) => local::data_dir(),
        (false, None, false) => None,
    };
    let host = options.host.unwrap_or(if start {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    });
    if let Some(dir) = &data
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        eprintln!("ferrocloud: can't make {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let app = Store::open(data.as_deref()).and_then(|store| App::new(Registry::standard(), store));
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            eprintln!("ferrocloud: {e}");
            return ExitCode::FAILURE;
        }
    };
    let address = SocketAddr::new(host, options.port);
    let listener = match tokio::net::TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("ferrocloud: can't listen on {address}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if start {
        welcome(options.port, data.as_deref());
        if options.open {
            open_console(options.port);
        }
    } else {
        match &data {
            Some(dir) => println!(
                "ferrocloud listening on {address}, data in {}",
                dir.display()
            ),
            None => println!("ferrocloud listening on {address}, data in memory"),
        }
    }
    serve(listener, app.clone(), stopped()).await;
    let stopping: Vec<_> = app
        .registry
        .services()
        .iter()
        .filter_map(|s| s.stop())
        .collect();
    // A stopped container gets a few seconds, so this takes at most three.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), join_all(stopping)).await;
    // Straight out, without waiting for open connections (the request
    // feed never ends): a container being stopped gets a few seconds.
    app.store.clean_up();
    std::process::exit(0)
}

/// The commands that ask a running ferrocloud something.
fn ask(options: &Options) -> ExitCode {
    let port = options.port;
    let Some(version) = local::running_version(port) else {
        if options.command != Command::Check {
            eprintln!("ferrocloud isn't running on port {port}: start it with `ferrocloud start`");
        }
        return ExitCode::FAILURE;
    };
    match options.command {
        Command::Status => {
            println!("ferrocloud {version} is running");
            println!("  Endpoint  {}", local::endpoint(port));
            println!("  Console   {}", local::console_url(port));
        }
        Command::Open => {
            if !local::can_open_browser() {
                println!("The console is at {}", local::console_url(port));
            } else if let Err(e) = local::open_browser(&local::console_url(port)) {
                eprintln!("ferrocloud: {e}");
                return ExitCode::FAILURE;
            }
        }
        Command::Reset => match local::ask(port, "POST", "/_ferrocloud/reset") {
            Some(reply) if reply.status == 200 => println!("Everything it held is deleted"),
            _ => {
                eprintln!("ferrocloud: the reset didn't work");
                return ExitCode::FAILURE;
            }
        },
        Command::Check | Command::Serve | Command::Start => {}
    }
    ExitCode::SUCCESS
}

#[tokio::main]
async fn main() -> ExitCode {
    let options = match options() {
        Ok(Some(options)) => options,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match options.command {
        Command::Serve | Command::Start => run(options).await,
        Command::Status | Command::Open | Command::Reset | Command::Check => ask(&options),
    }
}

/// Waits for all of them.
async fn join_all(all: Vec<ferrocloud::service::Worker>) {
    let tasks: Vec<_> = all.into_iter().map(tokio::spawn).collect();
    for task in tasks {
        let _ = task.await;
    }
}
