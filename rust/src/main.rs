#[cfg(not(any(target_os = "linux", target_os = "macos")))]
compile_error!("pybtop-rs supports Linux and macOS only");

mod app;
mod gpu;
#[cfg(target_os = "macos")]
mod macos;
mod model;
mod overlay;
mod process;
mod settings;
mod system;
mod ui;

use app::App;
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use model::{Gpu, Process, System};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::{
    io::{self, stdout, IsTerminal},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

enum Message {
    System(Box<System>),
    Processes(Vec<Process>),
    Gpus(Vec<Gpu>),
    Input(io::Result<Event>),
}

enum Request {
    Sample,
    Release,
}

// A slow sampler may queue one more refresh, never an unbounded backlog.
fn worker<T: Default + 'static>(
    tx: SyncSender<Message>,
    sample: fn(&mut T) -> Message,
) -> SyncSender<Request> {
    let (tick, requests) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut sampler = None;
        while let Ok(request) = requests.recv() {
            if matches!(request, Request::Release) {
                sampler = None;
                continue;
            }
            let result = sample(sampler.get_or_insert_with(T::default));
            if tx.send(result).is_err() {
                break;
            }
        }
    });
    tick
}

struct Screen;

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = disable_raw_mode();
    }
}

#[derive(Default)]
struct Timings {
    first: Option<Duration>,
    system: Option<Duration>,
    processes: Option<Duration>,
    frames: u64,
    elapsed: Duration,
}

fn local_clock() -> String {
    // Use the host's timezone without a subprocess or a date/time dependency.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut local = std::mem::MaybeUninit::uninit();
        if libc::localtime_r(&now, local.as_mut_ptr()).is_null() {
            return String::new();
        }
        let t = local.assume_init();
        format!("{:02}:{:02}:{:02}", t.tm_hour, t.tm_min, t.tm_sec)
    }
}

fn run(app: &mut App, start: Instant, times: &mut Timings) -> io::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        signal_hook::flag::register(sig, Arc::clone(&stop))?;
    }
    enable_raw_mode()?;
    let _screen = Screen;
    execute!(
        stdout(),
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    terminal.clear()?;
    let (tx, rx) = mpsc::sync_channel(128);
    let sys = worker(tx.clone(), |s: &mut system::SystemSampler| {
        Message::System(Box::new(s.sample()))
    });
    let procs = worker(tx.clone(), |s: &mut process::ProcessSampler| {
        Message::Processes(s.sample())
    });
    let gpu = worker(tx.clone(), |s: &mut gpu::GpuSampler| {
        Message::Gpus(s.sample())
    });
    thread::spawn(move || loop {
        let event = event::read();
        let failed = event.is_err();
        if tx.send(Message::Input(event)).is_err() || failed {
            break;
        }
    });
    let mut dirty = true;
    let mut next_clock = start;
    let mut last_tick = None;
    let mut active = (false, false, false);
    let mut gpu_loaded = false;
    while !app.quit && !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if app.settings.d.panels[0] && now >= next_clock {
            app.settings.d.clock = local_clock();
            next_clock = now + Duration::from_secs(1);
            dirty = true;
        }
        if app.expires.is_some_and(|deadline| deadline <= now) {
            app.settings.d.status.clear();
            app.expires = None;
            dirty = true;
        }
        let d = &app.settings.d;
        let interval = Duration::from_millis(d.interval);
        let due = last_tick.is_none_or(|last: Instant| now >= last + interval);
        let next = (
            !d.paused,
            !d.paused && d.panels[3],
            !d.paused && d.show_gpu && d.panels[0],
        );
        if next.0 && (due || !active.0) {
            let _ = sys.try_send(Request::Sample);
            last_tick = Some(now);
        }
        if next.1 && (due || !active.1) {
            let _ = procs.try_send(Request::Sample);
        }
        if next.2 && (due || !gpu_loaded || !active.2) {
            gpu_loaded |= gpu.try_send(Request::Sample).is_ok();
        } else if gpu_loaded && (!d.show_gpu || !d.panels[0]) {
            // Keep the driver loaded during pause, but release it on the worker
            // thread when hidden. Retry if a previous sample is still queued.
            if gpu.try_send(Request::Release).is_ok() {
                gpu_loaded = false;
            }
        }
        active = next;
        if dirty {
            let draw = Instant::now();
            terminal.draw(|f| {
                ui::draw(f, &mut app.settings.d);
                overlay::draw(f, app);
            })?;
            times.frames += 1;
            times.elapsed += draw.elapsed();
            times.first.get_or_insert_with(|| start.elapsed());
            dirty = false;
        }
        let mut deadline = now + Duration::from_millis(100);
        if let Some(last) = last_tick.filter(|_| active.0) {
            deadline = deadline.min(last + interval);
        }
        if let Some(expires) = app.expires {
            deadline = deadline.min(expires);
        }
        let msg = match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(msg) => msg,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // Coalesce key repeats and simultaneous samples without starving the next draw.
        for msg in std::iter::once(msg).chain(rx.try_iter().take(63)) {
            match msg {
                Message::Input(event) => {
                    let event = event?;
                    if matches!(event, Event::Resize(..)) {
                        terminal.clear()?;
                    }
                    dirty |= app.input(event);
                    if app.quit {
                        break;
                    }
                    continue;
                }
                _ if app.settings.d.paused => continue,
                Message::System(sys) => {
                    app.system(*sys);
                    times.system.get_or_insert_with(|| start.elapsed());
                }
                Message::Processes(procs) => {
                    app.processes(procs);
                    times.processes.get_or_insert_with(|| start.elapsed());
                }
                Message::Gpus(gpus) if app.settings.d.show_gpu && app.settings.d.panels[0] => {
                    app.gpus(gpus)
                }
                Message::Gpus(_) => continue,
            }
            dirty = true;
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    match launch() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pybtop-rs: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn launch() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let Some(cli) = settings::parse(std::env::args().skip(1))? else {
        return Ok(());
    };
    if !io::stdin().is_terminal() || !stdout().is_terminal() {
        return Err("an interactive terminal is required (try --help)".into());
    }
    let mut app = App::new(settings::Settings::load(&cli));
    let configured_gpu = app.settings.d.show_gpu;
    if cli.no_gpu {
        app.settings.d.show_gpu = false;
    }
    let original = app.settings.serialize();
    let mut times = Timings::default();
    run(&mut app, start, &mut times)?;
    if cli.debug {
        eprintln!(
            "First frame {:?}, system {:?}, processes {:?}, {} frames, mean draw {:?}",
            times.first,
            times.system,
            times.processes,
            times.frames,
            times.elapsed.div_f64(times.frames.max(1) as f64)
        );
    }
    let current = app.settings.serialize();
    if current != original {
        if cli.no_gpu && !app.settings.d.show_gpu {
            app.settings.d.show_gpu = configured_gpu;
        }
        settings::save(&app.settings.serialize())?;
    }
    Ok(())
}
