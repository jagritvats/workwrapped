//! Terminal loader: per-act spinners, live timers, teasers, rotating jokes and a
//! countdown bar to the time budget. Writes to stderr only, so stdout stays clean
//! for the summary / `--json`.
//!
//! Modes:
//! - `Fancy`: animated, redraws in place (TTY stderr with ANSI support).
//! - `Plain`: one line per event, no cursor tricks (non-TTY, `TERM=dumb`, legacy console).
//! - `Silent`: nothing at all (`--json`).

use crate::collectors::{ActId, ScanEvent};
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const FRAME: Duration = Duration::from_millis(80);
const JOKE_EVERY: Duration = Duration::from_millis(1800);

const JOKES: &[&str] = &[
    "asking your git stash how it's feeling…",
    "counting how many times you said \"please\"…",
    "measuring the node_modules black hole…",
    "reading your 3 AM commit messages (sorry)…",
    "estimating your tab-hoarding coefficient…",
    "checking if that side project is still breathing…",
    "translating \"wip\" into English…",
    "interviewing your laptop about its uptime trauma…",
    "tallying \"You're absolutely right!\"…",
    "looking for the reboot you keep postponing…",
    "weighing your Downloads folder in installers…",
    "sorting rage prompts by caps-lock intensity…",
    "finding the meeting that should have been an email…",
    "nothing leaves this machine, pinky promise…",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoaderMode {
    Silent,
    Plain,
    Fancy { color: bool },
}

impl LoaderMode {
    /// Picks a mode from flags + environment: `--json` = silent; non-TTY stderr,
    /// `TERM=dumb` or a console without ANSI support = plain; otherwise animated.
    /// `NO_COLOR` / `--no-color` keep the animation but drop colors.
    pub fn detect(json: bool, no_color: bool) -> Self {
        if json {
            return LoaderMode::Silent;
        }
        let no_color = no_color || std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        // Escape hatch / debugging: WORKWRAPPED_LOADER=plain|fancy|silent.
        match std::env::var("WORKWRAPPED_LOADER").as_deref() {
            Ok("silent") => return LoaderMode::Silent,
            Ok("plain") => return LoaderMode::Plain,
            Ok("fancy") => return LoaderMode::Fancy { color: !no_color },
            _ => {}
        }
        if !std::io::stderr().is_terminal() {
            return LoaderMode::Plain;
        }
        if std::env::var("TERM").is_ok_and(|t| t == "dumb") {
            return LoaderMode::Plain;
        }
        if !term::enable_ansi() {
            return LoaderMode::Plain;
        }
        LoaderMode::Fancy { color: !no_color }
    }
}

#[derive(Debug, Clone)]
enum ActState {
    Waiting,
    Running,
    Done { ms: u64, teaser: String },
    TimedOut,
    Failed,
}

struct State {
    acts: Vec<(ActId, ActState)>,
    finalizing: bool,
    joke_idx: usize,
    lines_drawn: usize,
    /// Pre-scan phase text ("finding your repos…"); replaces the joke while set.
    phase: Option<&'static str>,
    /// Progress actually drawn (0..=1). Eases toward the target and never goes back.
    shown: f64,
    /// When the last act settled (done/timed out/failed): drives the in-slice creep.
    last_settle: Option<Instant>,
}

struct Shared {
    state: Mutex<State>,
    stop: Mutex<bool>,
    wake: Condvar,
}

/// The terminal loader. Feed it [`ScanEvent`]s through [`Loader::event`] (it is
/// `Sync`, so `|e| loader.event(e)` works as the progress callback), then call
/// [`Loader::finish`].
pub struct Loader {
    mode: LoaderMode,
    start: Instant,
    budget: Option<Duration>,
    shared: Arc<Shared>,
    ticker: Option<JoinHandle<()>>,
    finished: bool,
}

static CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);

impl Loader {
    /// `budget` = time from `start` until the scan deadline (None = unbounded scan).
    pub fn start(
        mode: LoaderMode,
        acts: &[ActId],
        start: Instant,
        budget: Option<Duration>,
        year: i32,
    ) -> Self {
        let seed = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0) as usize)
            % JOKES.len();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                acts: acts.iter().map(|a| (*a, ActState::Waiting)).collect(),
                finalizing: false,
                joke_idx: seed,
                lines_drawn: 0,
                phase: None,
                shown: 0.0,
                last_settle: None,
            }),
            stop: Mutex::new(false),
            wake: Condvar::new(),
        });

        let mut loader = Loader {
            mode,
            start,
            budget,
            shared,
            ticker: None,
            finished: false,
        };

        match mode {
            LoaderMode::Silent => {}
            LoaderMode::Plain => {
                let budget_txt = budget
                    .map(|b| format!(", {} budget", secs(b)))
                    .unwrap_or_default();
                eprintln!(
                    "workwrapped: scanning your {year} locally ({} acts{budget_txt}; nothing leaves this machine)",
                    acts.len()
                );
            }
            LoaderMode::Fancy { color } => {
                let p = Pal::new(color);
                term::install_cursor_guard();
                let mut err = std::io::stderr().lock();
                let _ = write!(
                    err,
                    "\n  {}{}workwrapped{} {}· your {year}, scanned 100% locally{}\n\n",
                    p.bold, p.magenta, p.reset, p.dim, p.reset
                );
                let _ = write!(err, "\x1b[?25l");
                CURSOR_HIDDEN.store(true, Ordering::SeqCst);
                let _ = err.flush();
                drop(err);

                let shared = Arc::clone(&loader.shared);
                let (start, budget) = (loader.start, loader.budget);
                loader.ticker = std::thread::Builder::new()
                    .name("ww-loader".into())
                    .spawn(move || {
                        let mut frame = 0usize;
                        let mut last_joke = Instant::now();
                        loop {
                            {
                                let mut st = shared.state.lock().unwrap_or_else(|e| e.into_inner());
                                if last_joke.elapsed() >= JOKE_EVERY {
                                    st.joke_idx = (st.joke_idx + 1) % JOKES.len();
                                    last_joke = Instant::now();
                                }
                                draw(&mut st, frame, start, budget, &Pal::new(color), None);
                            }
                            frame = frame.wrapping_add(1);
                            let stop = shared.stop.lock().unwrap_or_else(|e| e.into_inner());
                            let (stop, _) = shared
                                .wake
                                .wait_timeout(stop, FRAME)
                                .unwrap_or_else(|e| e.into_inner());
                            if *stop {
                                break;
                            }
                        }
                    })
                    .ok();
            }
        }
        loader
    }

    pub fn mode(&self) -> LoaderMode {
        self.mode
    }

    /// Shows a pre-scan phase ("finding your repos…") until cleared with `None`,
    /// so the terminal is never blank while sources are being discovered.
    pub fn set_phase(&self, phase: Option<&'static str>) {
        if self.mode == LoaderMode::Silent {
            return;
        }
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.phase = phase;
        drop(st);
        if let (LoaderMode::Plain, Some(text)) = (self.mode, phase) {
            eprintln!("  {text}");
        }
    }

    /// Progress callback.
    pub fn event(&self, ev: ScanEvent) {
        if self.mode == LoaderMode::Silent {
            return;
        }
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let set = |st: &mut State, act: ActId, s: ActState| {
            if let Some(slot) = st.acts.iter_mut().find(|(a, _)| *a == act) {
                slot.1 = s;
            }
        };
        if matches!(
            ev,
            ScanEvent::ActFinished { .. }
                | ScanEvent::ActTimedOut { .. }
                | ScanEvent::ActFailed { .. }
        ) {
            st.last_settle = Some(Instant::now());
        }
        match &ev {
            ScanEvent::ActStarted { act } => set(&mut st, *act, ActState::Running),
            ScanEvent::ActFinished { act, ms, teaser } => set(
                &mut st,
                *act,
                ActState::Done {
                    ms: *ms,
                    teaser: teaser.clone(),
                },
            ),
            ScanEvent::ActTimedOut { act } => set(&mut st, *act, ActState::TimedOut),
            ScanEvent::ActFailed { act } => set(&mut st, *act, ActState::Failed),
            ScanEvent::Finalizing => st.finalizing = true,
        }
        if self.mode == LoaderMode::Plain {
            match ev {
                ScanEvent::ActStarted { .. } => {}
                ScanEvent::ActFinished { act, ms, teaser } => eprintln!(
                    "  [done]  Act {} {}: {} ({:.1}s)",
                    act.numeral(),
                    act.title(),
                    teaser,
                    ms as f64 / 1000.0
                ),
                ScanEvent::ActTimedOut { act } => eprintln!(
                    "  [late]  Act {} {}: out of time, skipped",
                    act.numeral(),
                    act.title()
                ),
                ScanEvent::ActFailed { act } => eprintln!(
                    "  [fail]  Act {} {}: collector crashed, skipped",
                    act.numeral(),
                    act.title()
                ),
                ScanEvent::Finalizing => eprintln!("  crunching the finale…"),
            }
        }
    }

    /// Stops the animation and prints the closing line (+ output path, if any).
    pub fn finish(mut self, punchline: &str, out_path: Option<&Path>) {
        self.finish_inner(Some((punchline, out_path)));
    }

    fn finish_inner(&mut self, closing: Option<(&str, Option<&Path>)>) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(handle) = self.ticker.take() {
            *self.shared.stop.lock().unwrap_or_else(|e| e.into_inner()) = true;
            self.shared.wake.notify_all();
            let _ = handle.join();
        }
        let total = self.start.elapsed().as_secs_f64();
        match self.mode {
            LoaderMode::Silent => {}
            LoaderMode::Plain => {
                if let Some((line, path)) = closing {
                    eprintln!("  {line} ({total:.1}s)");
                    if let Some(path) = path {
                        eprintln!("  -> {}", path.display());
                    }
                }
            }
            LoaderMode::Fancy { color } => {
                let p = Pal::new(color);
                let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let closing_line = closing.map(|(line, _)| {
                    format!(
                        "{}{}✨ {line}{} {}({total:.1}s){}",
                        p.bold, p.lime, p.reset, p.dim, p.reset
                    )
                });
                draw(&mut st, 0, self.start, self.budget, &p, Some(closing_line));
                let mut err = std::io::stderr().lock();
                if let Some((_, Some(path))) = closing {
                    let _ = writeln!(
                        err,
                        "  {}→{} {}{}{}",
                        p.magenta,
                        p.reset,
                        p.bold,
                        path.display(),
                        p.reset
                    );
                }
                let _ = writeln!(err);
                let _ = write!(err, "\x1b[?25h");
                CURSOR_HIDDEN.store(false, Ordering::SeqCst);
                let _ = err.flush();
            }
        }
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        // Panics / early returns: stop the ticker and always give the cursor back.
        self.finish_inner(None);
    }
}

struct Pal {
    reset: &'static str,
    bold: &'static str,
    dim: &'static str,
    lime: &'static str,
    magenta: &'static str,
    amber: &'static str,
    red: &'static str,
    cyan: &'static str,
}

impl Pal {
    fn new(color: bool) -> Self {
        if color {
            Pal {
                reset: "\x1b[0m",
                bold: "\x1b[1m",
                dim: "\x1b[2m",
                lime: "\x1b[92m",
                magenta: "\x1b[95m",
                amber: "\x1b[33m",
                red: "\x1b[91m",
                cyan: "\x1b[96m",
            }
        } else {
            Pal {
                reset: "",
                bold: "",
                dim: "",
                lime: "",
                magenta: "",
                amber: "",
                red: "",
                cyan: "",
            }
        }
    }
}

fn act_emoji(act: ActId, teaser: &str) -> &'static str {
    if teaser.starts_with("no ") {
        return "🤷";
    }
    match act {
        ActId::Laptop => "👀",
        ActId::Agents => "😬",
        ActId::Graveyard => "🪦",
        ActId::Torture => "🔥",
    }
}

/// Redraws the whole block in place. `closing` = final frame (no spinner/bar).
fn draw(
    st: &mut State,
    frame: usize,
    start: Instant,
    budget: Option<Duration>,
    p: &Pal,
    closing: Option<Option<String>>,
) {
    let width = term::width().clamp(40, 200);
    let elapsed = start.elapsed();
    let spin = SPINNER[frame % SPINNER.len()];
    let mut lines: Vec<String> = Vec::new();

    for (act, state) in &st.acts {
        let label = format!("Act {:<3} {:<17}", act.numeral(), act.title());
        let line = match state {
            ActState::Waiting | ActState::Running => {
                if closing.is_some() {
                    format!("  {}·{} {}{label}{}", p.dim, p.reset, p.dim, p.reset)
                } else {
                    format!(
                        "  {}{spin}{} {label} {}{:.1}s{}",
                        p.cyan,
                        p.reset,
                        p.dim,
                        elapsed.as_secs_f64(),
                        p.reset
                    )
                }
            }
            ActState::Done { ms, teaser } => format!(
                "  {}✔{} {}{label}{} {teaser} {}  {}{:.1}s{}",
                p.lime,
                p.reset,
                p.bold,
                p.reset,
                act_emoji(*act, teaser),
                p.dim,
                *ms as f64 / 1000.0,
                p.reset
            ),
            ActState::TimedOut => format!(
                "  {}⏱{} {label} {}out of time, kept what we had{}",
                p.amber, p.reset, p.amber, p.reset
            ),
            ActState::Failed => format!(
                "  {}✖{} {label} {}collector tripped, skipped{}",
                p.red, p.reset, p.red, p.reset
            ),
        };
        lines.push(line);
    }
    lines.push(String::new());

    match &closing {
        Some(Some(text)) => lines.push(format!("  {text}")),
        Some(None) => lines.push(String::new()),
        None => {
            let joke = if let Some(phase) = st.phase {
                phase
            } else if st.finalizing {
                "crunching the finale…"
            } else {
                JOKES[st.joke_idx % JOKES.len()]
            };
            let target = progress_target(st, elapsed, budget);
            // Ease toward the target (smooth, never jumps, never goes backwards).
            st.shown = (st.shown + (target - st.shown) * 0.18)
                .max(st.shown)
                .min(0.99);
            let frac = st.shown;
            let cells = 22usize;
            let exact = frac * cells as f64;
            let filled = (exact.floor() as usize).min(cells);
            // Shimmering head cell gives motion even when progress is crawling.
            let head = if filled < cells {
                ["╸", "━"][frame / 3 % 2]
            } else {
                ""
            };
            let rest = cells - filled - usize::from(filled < cells);
            let tint = if budget.is_some() && frac > 0.85 {
                p.amber
            } else {
                p.magenta
            };
            let clock = match budget {
                Some(b) if !b.is_zero() => format!("{:.1}s/{}", elapsed.as_secs_f64(), secs(b)),
                _ => format!("{:.1}s", elapsed.as_secs_f64()),
            };
            let bar = format!(
                "{tint}{}{head}{}{}{} {}{:>3}%{} {}{clock}{}",
                "━".repeat(filled),
                p.dim,
                "─".repeat(rest),
                p.reset,
                p.bold,
                (frac * 100.0).round() as u32,
                p.reset,
                p.dim,
                p.reset
            );
            lines.push(format!("  {bar}  {}{joke}{}", p.dim, p.reset));
        }
    }

    let mut out = String::new();
    if st.lines_drawn > 0 {
        out.push_str(&format!("\x1b[{}A", st.lines_drawn));
    }
    for line in &lines {
        out.push_str("\r\x1b[2K");
        out.push_str(&truncate_visible(line, width.saturating_sub(2)));
        out.push('\n');
    }
    st.lines_drawn = lines.len();
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(out.as_bytes());
    let _ = err.flush();
}

/// Where the bar should be heading (0..=0.99). Blends real progress (acts done)
/// with a time-based "illusion" so it always creeps forward:
/// - time-boxed scans: elapsed / budget;
/// - unbounded scans: an asymptotic curve that slows down but never stalls.
///
/// The bar only reaches 100% in the closing frame.
fn progress_target(st: &State, elapsed: Duration, budget: Option<Duration>) -> f64 {
    if st.phase.is_some() {
        // Discovery: crawl to ~8% so the bar is visibly alive.
        return (0.08 * (1.0 - (-elapsed.as_secs_f64() / 0.6).exp())).min(0.08);
    }
    let n = st.acts.len().max(1) as f64;
    let done = st
        .acts
        .iter()
        .filter(|(_, s)| !matches!(s, ActState::Waiting | ActState::Running))
        .count() as f64;
    let real = 0.08 + 0.84 * (done / n);
    let t = elapsed.as_secs_f64();
    let illusion = match budget {
        Some(b) if !b.is_zero() => 0.92 * (t / b.as_secs_f64()),
        _ => 0.92 * (1.0 - (-t / 5.0).exp()),
    };
    // Each unfinished act may only "borrow" up to most of its own slice, so the
    // bar never claims more than the next act's completion would give.
    let ceiling = 0.08 + 0.84 * ((done + 0.85) / n);
    // In-slice creep: while the remaining acts run, keep sliding into the next
    // slice (fast at first, then slower) so the bar never visibly stalls.
    let since = st.last_settle.map_or(t, |at| at.elapsed().as_secs_f64());
    let creep = if done < n {
        0.84 / n * 0.85 * (1.0 - (-since / 1.6).exp())
    } else {
        0.0
    };
    let target = (real + creep)
        .max(illusion.min(ceiling))
        .min(ceiling.max(real));
    if st.finalizing {
        target.max(0.95)
    } else {
        target
    }
}

/// "8s" / "7.5s".
fn secs(d: Duration) -> String {
    let s = d.as_secs_f64();
    if (s - s.round()).abs() < 0.05 {
        format!("{s:.0}s")
    } else {
        format!("{s:.1}s")
    }
}

/// Truncates to `max` visible columns, skipping ANSI escapes (emoji count as 2).
fn truncate_visible(s: &str, max: usize) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cols = 0usize;
    let mut chars = s.chars().peekable();
    let mut truncated = false;
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            out.push(c);
            for n in chars.by_ref() {
                out.push(n);
                if n.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        let w = if (c as u32) >= 0x1F000 { 2 } else { 1 };
        if cols + w > max {
            truncated = true;
            break;
        }
        cols += w;
        out.push(c);
    }
    if truncated {
        out.push_str("\x1b[0m");
    }
    out
}

/// Small platform layer: ANSI enablement, terminal width, cursor restore on Ctrl-C.
mod term {
    use super::CURSOR_HIDDEN;
    use std::sync::atomic::Ordering;

    #[cfg(windows)]
    mod sys {
        pub type Handle = *mut core::ffi::c_void;
        pub const STD_ERROR_HANDLE: u32 = -12i32 as u32;
        pub const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;

        #[repr(C)]
        #[derive(Default)]
        pub struct Coord {
            pub x: i16,
            pub y: i16,
        }
        #[repr(C)]
        #[derive(Default)]
        pub struct SmallRect {
            pub left: i16,
            pub top: i16,
            pub right: i16,
            pub bottom: i16,
        }
        #[repr(C)]
        #[derive(Default)]
        pub struct ScreenBufferInfo {
            pub size: Coord,
            pub cursor: Coord,
            pub attributes: u16,
            pub window: SmallRect,
            pub max_size: Coord,
        }

        #[link(name = "kernel32")]
        extern "system" {
            pub fn GetStdHandle(which: u32) -> Handle;
            pub fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
            pub fn SetConsoleMode(h: Handle, mode: u32) -> i32;
            pub fn GetConsoleScreenBufferInfo(h: Handle, info: *mut ScreenBufferInfo) -> i32;
            pub fn SetConsoleCtrlHandler(
                handler: Option<unsafe extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }
    }

    /// Makes sure stderr interprets ANSI escapes. On Windows this turns on virtual
    /// terminal processing (a no-op in Windows Terminal; legacy consoles that refuse
    /// it get the plain loader instead).
    pub fn enable_ansi() -> bool {
        #[cfg(windows)]
        unsafe {
            let h = sys::GetStdHandle(sys::STD_ERROR_HANDLE);
            if h.is_null() || h as isize == -1 {
                return false;
            }
            let mut mode = 0u32;
            if sys::GetConsoleMode(h, &mut mode) == 0 {
                // Not a real console (e.g. mintty pipe): trust the TERM variable.
                return std::env::var_os("TERM").is_some();
            }
            if mode & sys::ENABLE_VIRTUAL_TERMINAL_PROCESSING != 0 {
                return true;
            }
            sys::SetConsoleMode(h, mode | sys::ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
        #[cfg(not(windows))]
        {
            true
        }
    }

    pub fn width() -> usize {
        if let Some(w) = std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.trim().parse::<usize>().ok())
            .filter(|w| *w > 0)
        {
            return w;
        }
        platform_width().unwrap_or(80)
    }

    #[cfg(windows)]
    fn platform_width() -> Option<usize> {
        unsafe {
            let h = sys::GetStdHandle(sys::STD_ERROR_HANDLE);
            let mut info = sys::ScreenBufferInfo::default();
            if sys::GetConsoleScreenBufferInfo(h, &mut info) == 0 {
                return None;
            }
            let w = (info.window.right - info.window.left + 1) as i32;
            (w > 0).then_some(w as usize)
        }
    }

    #[cfg(unix)]
    fn platform_width() -> Option<usize> {
        #[repr(C)]
        struct Winsize {
            row: u16,
            col: u16,
            xpixel: u16,
            ypixel: u16,
        }
        extern "C" {
            fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;
        let mut ws = Winsize {
            row: 0,
            col: 0,
            xpixel: 0,
            ypixel: 0,
        };
        let ok = unsafe { ioctl(2, TIOCGWINSZ, &mut ws as *mut Winsize) } == 0;
        let _ = (ws.row, ws.xpixel, ws.ypixel);
        (ok && ws.col > 0).then_some(ws.col as usize)
    }

    #[cfg(not(any(windows, unix)))]
    fn platform_width() -> Option<usize> {
        None
    }

    const SHOW_CURSOR: &[u8] = b"\x1b[?25h\x1b[0m\n";

    /// On Ctrl-C, put the cursor back before the process dies.
    pub fn install_cursor_guard() {
        static INSTALLED: std::sync::Once = std::sync::Once::new();
        INSTALLED.call_once(|| {
            #[cfg(windows)]
            unsafe {
                unsafe extern "system" fn handler(_ctrl: u32) -> i32 {
                    if CURSOR_HIDDEN.load(Ordering::SeqCst) {
                        use std::io::Write;
                        let mut err = std::io::stderr();
                        let _ = err.write_all(SHOW_CURSOR);
                        let _ = err.flush();
                    }
                    0 // not handled: let the default handler terminate the process
                }
                sys::SetConsoleCtrlHandler(Some(handler), 1);
            }
            #[cfg(unix)]
            unsafe {
                extern "C" {
                    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
                    fn write(fd: i32, buf: *const std::ffi::c_void, n: usize) -> isize;
                    fn _exit(code: i32) -> !;
                }
                extern "C" fn handler(sig: i32) {
                    unsafe {
                        if CURSOR_HIDDEN.load(Ordering::SeqCst) {
                            write(2, SHOW_CURSOR.as_ptr().cast(), SHOW_CURSOR.len());
                        }
                        _exit(128 + sig);
                    }
                }
                const SIGINT: i32 = 2;
                const SIGTERM: i32 = 15;
                signal(SIGINT, handler);
                signal(SIGTERM, handler);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation_ignores_escapes() {
        let s = "\x1b[1mhello world\x1b[0m";
        let t = truncate_visible(s, 5);
        assert!(t.starts_with("\x1b[1mhello"));
        assert!(!t.contains("world"));
        assert_eq!(truncate_visible("abc", 10), "abc");
    }

    #[test]
    fn silent_loader_is_inert() {
        let l = Loader::start(
            LoaderMode::Silent,
            &ActId::ALL,
            Instant::now(),
            Some(Duration::from_secs(1)),
            2026,
        );
        l.event(ScanEvent::ActStarted { act: ActId::Agents });
        l.finish("done", None);
    }
}
