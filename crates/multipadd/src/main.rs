use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use multipad_core::{Gesture, Touch};
use multipad_evdev::{InputDevice, list_devices};
use multipad_niri::FocusHandle;
use multipad_protocol::{Config, GestureEvent};
use nix::unistd::{Gid, Uid, chown};
use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

#[derive(Debug, Parser)]
#[command(version, about = "Four-zone raw touchpad gesture daemon for niri")]
struct Args {
    /// JSON configuration file.
    #[arg(short, long, default_value = "~/.config/multipad/config.json")]
    config: String,

    /// List readable evdev devices and exit.
    #[arg(long)]
    list_devices: bool,

    /// Validate the config and input device, then exit.
    #[arg(long)]
    check: bool,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("multipadd: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args = Args::parse();
    if args.list_devices {
        print_devices();
        return Ok(());
    }

    let runtime = RuntimeConfig::load(&args.config)?;
    let input = InputDevice::open(&runtime.device)
        .with_context(|| format!("failed to use input selector {:?}", runtime.device))?;

    if args.check {
        println!("configuration: {}", runtime.config_path.display());
        println!("input: {} ({})", input.path().display(), input.name());
        println!(
            "ranges: x={}..{} y={}..{}",
            input.x_range().0,
            input.x_range().1,
            input.y_range().0,
            input.y_range().1
        );
        println!("event socket: {}", runtime.socket.display());
        match &runtime.niri_socket {
            Some(path) => println!("niri socket: {}", path.display()),
            None => println!("niri socket: disabled"),
        }
        return Ok(());
    }

    run_daemon(&runtime, input)
}

fn print_devices() {
    let devices = list_devices();
    if devices.is_empty() {
        println!("no readable evdev devices found");
        return;
    }
    for device in devices {
        let marker = if device.compatible { "touchpad" } else { "-" };
        println!("{:<8} {} ({})", marker, device.path.display(), device.name);
    }
}

struct RuntimeConfig {
    config_path: PathBuf,
    config: Config,
    device: String,
    socket: PathBuf,
    niri_socket: Option<PathBuf>,
}

impl RuntimeConfig {
    fn load(config_path: &str) -> Result<Self> {
        let config_path = expand_path(config_path, "config")?;
        let file = File::open(&config_path)
            .with_context(|| format!("cannot open config {}", config_path.display()))?;
        let config = Config::from_reader(file)
            .with_context(|| format!("invalid config {}", config_path.display()))?;
        let device = if config.device == "auto" {
            "auto".to_owned()
        } else {
            expand_path(&config.device, "device")?
                .to_string_lossy()
                .into_owned()
        };
        let socket = expand_path(&config.socket, "socket")?;
        let niri_socket = config
            .niri_socket
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .map(|value| expand_path(value, "niri_socket"))
            .transpose()?;

        Ok(Self {
            config_path,
            config,
            device,
            socket,
            niri_socket,
        })
    }
}

fn expand_path(value: &str, field: &str) -> Result<PathBuf> {
    let expanded = shellexpand::full(value)
        .map_err(|error| anyhow!("cannot expand {field} path {value:?}: {error}"))?;
    Ok(PathBuf::from(expanded.as_ref()))
}

enum Message {
    Frame(Vec<Touch>),
    Client(UnixStream),
    InputError(io::Error),
    AcceptError(io::Error),
    Stop,
}

fn run_daemon(runtime: &RuntimeConfig, input: InputDevice) -> Result<()> {
    let gesture_config = runtime.config.gesture_config()?;
    let mut gesture = Gesture::new(gesture_config);
    let focus = match &runtime.niri_socket {
        Some(path) => {
            FocusHandle::spawn(path.clone()).context("cannot start niri focus watcher")?
        }
        None => FocusHandle::disabled(),
    };
    let (listener, _socket_guard) = bind_event_socket(&runtime.socket)?;

    println!(
        "multipadd: {} ({}) x={}..{} y={}..{}",
        input.path().display(),
        input.name(),
        input.x_range().0,
        input.x_range().1,
        input.y_range().0,
        input.y_range().1
    );
    println!("multipadd: listening on {}", runtime.socket.display());

    let stopping = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel();
    install_signal_handler(Arc::clone(&stopping), sender.clone())?;
    spawn_input_reader(input, sender.clone()).context("cannot start evdev input thread")?;
    spawn_acceptor(listener, Arc::clone(&stopping), sender)
        .context("cannot start socket accept thread")?;

    let mut clients = Vec::new();
    loop {
        match receiver.recv().context("daemon worker threads stopped")? {
            Message::Frame(frame) => {
                let Some(update) = gesture.update(&frame) else {
                    continue;
                };
                let binding = &runtime.config.zones[update.zone];
                let focused = focus.current();
                if !binding.accepts(&focused.app_id) {
                    continue;
                }
                let event = GestureEvent::new(update, binding, focused.app_id, focused.title);
                broadcast(&event, &mut clients)?;
            }
            Message::Client(client) => clients.push(client),
            Message::InputError(error) => return Err(error).context("input device read failed"),
            Message::AcceptError(error) => return Err(error).context("event socket failed"),
            Message::Stop => {
                stopping.store(true, Ordering::Relaxed);
                eprintln!("multipadd: stopped");
                return Ok(());
            }
        }
    }
}

fn install_signal_handler(stopping: Arc<AtomicBool>, sender: mpsc::Sender<Message>) -> Result<()> {
    ctrlc::set_handler(move || {
        if !stopping.swap(true, Ordering::Relaxed) {
            let _ = sender.send(Message::Stop);
        }
    })
    .context("cannot install signal handler")
}

fn spawn_input_reader(mut input: InputDevice, sender: mpsc::Sender<Message>) -> io::Result<()> {
    thread::Builder::new()
        .name("multipad-evdev".into())
        .spawn(move || {
            loop {
                match input.next_frame() {
                    Ok(frame) => {
                        if sender.send(Message::Frame(frame)).is_err() {
                            break;
                        }
                    }
                    Err(error) => {
                        let _ = sender.send(Message::InputError(error));
                        break;
                    }
                }
            }
        })?;
    Ok(())
}

fn spawn_acceptor(
    listener: UnixListener,
    stopping: Arc<AtomicBool>,
    sender: mpsc::Sender<Message>,
) -> io::Result<()> {
    thread::Builder::new()
        .name("multipad-socket".into())
        .spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((client, _)) => {
                        if let Err(error) =
                            client.set_write_timeout(Some(Duration::from_millis(100)))
                        {
                            eprintln!("multipadd: cannot configure client socket: {error}");
                        } else if sender.send(Message::Client(client)).is_err() {
                            return;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(error) => {
                        let _ = sender.send(Message::AcceptError(error));
                        return;
                    }
                }
            }
        })?;
    Ok(())
}

fn broadcast(event: &GestureEvent, clients: &mut Vec<UnixStream>) -> Result<()> {
    let mut line = serde_json::to_vec(event).context("cannot serialize gesture event")?;
    line.push(b'\n');

    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(&line);
    let _ = stdout.flush();
    clients.retain_mut(|client| client.write_all(&line).is_ok());
    Ok(())
}

struct SocketGuard {
    path: PathBuf,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn bind_event_socket(path: &Path) -> Result<(UnixListener, SocketGuard)> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .with_context(|| format!("cannot create socket directory {}", parent.display()))?;

    remove_stale_socket(path)?;
    let listener = UnixListener::bind(path)
        .with_context(|| format!("cannot bind event socket {}", path.display()))?;
    let guard = SocketGuard {
        path: path.to_owned(),
    };
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))
        .with_context(|| format!("cannot set permissions on {}", path.display()))?;
    chown_to_sudo_user(path);
    listener
        .set_nonblocking(true)
        .context("cannot make event socket nonblocking")?;

    Ok((listener, guard))
}

fn remove_stale_socket(path: &Path) -> Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context("cannot inspect existing event socket"),
    };
    if !metadata.file_type().is_socket() {
        bail!("refusing to replace non-socket path {}", path.display());
    }

    match UnixStream::connect(path) {
        Ok(_) => bail!(
            "another multipadd instance is listening on {}",
            path.display()
        ),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            fs::remove_file(path)
                .with_context(|| format!("cannot remove stale socket {}", path.display()))?;
        }
        Err(error) => {
            return Err(error)
                .with_context(|| format!("cannot test existing socket {}", path.display()));
        }
    }
    Ok(())
}

fn chown_to_sudo_user(path: &Path) {
    let Some(uid) = env::var("SUDO_UID")
        .ok()
        .and_then(|value| value.parse().ok())
    else {
        return;
    };
    let Some(gid) = env::var("SUDO_GID")
        .ok()
        .and_then(|value| value.parse().ok())
    else {
        return;
    };
    if let Err(error) = chown(path, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid))) {
        eprintln!(
            "multipadd: warning: cannot give {} to the sudo user: {error}",
            path.display()
        );
    }
}
