//! Programs in a terminal, ended in every way there is: the terminal has to be as it was found each time.
//!
//! This file is three programs. The test opens a pseudo-terminal for each case and runs itself in it as a small shell
//! with job control, which runs itself as the program of that case. The shell compares the terminal's modes before and
//! after and says how the program ended; the test types, sends signals and reads what the terminal was sent.

#[cfg(not(unix))]
fn main() {
    use brightkiln::{term, ErrorKind};
    let e = term::Terminal::open(&term::TerminalOptions::default()).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Unsupported);
    assert_eq!(term::size(), None);
    println!("term_session: opening a terminal says it is not supported here: ok");
}

#[cfg(unix)]
fn main() {
    unix::main();
}

#[cfg(unix)]
mod unix {
    use brightkiln::term::{RawEvent, Terminal, TerminalOptions};
    use brightkiln::ErrorKind;
    use std::ffi::{c_char, c_int, c_ulong, CStr};
    use std::fs::File;
    use std::io::{BufRead, Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Command, ExitStatus, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const MAC: bool = cfg!(target_os = "macos");
    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIGQUIT: i32 = 3;
    const SIGABRT: i32 = 6;
    const SIGKILL: i32 = 9;
    const SIGSEGV: i32 = 11;
    const SIGTERM: i32 = 15;
    const SIGTTOU: i32 = 22;
    const SIGCONT: i32 = if MAC { 19 } else { 18 };
    const SIGSTOP: i32 = if MAC { 17 } else { 19 };
    const TIOCSWINSZ: c_ulong = if MAC { 0x8008_7467 } else { 0x5414 };
    const TIOCSCTTY: c_ulong = if MAC { 0x2000_7461 } else { 0x540E };
    const O_RDWR: c_int = 2;
    const O_NOCTTY: c_int = if MAC { 0x2_0000 } else { 0x100 };
    const WUNTRACED: c_int = 2;
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    const LIMIT: Duration = Duration::from_secs(60);

    extern "C" {
        fn posix_openpt(flags: c_int) -> c_int;
        fn grantpt(fd: c_int) -> c_int;
        fn unlockpt(fd: c_int) -> c_int;
        fn ptsname(fd: c_int) -> *const c_char;
        fn setsid() -> i32;
        fn setpgid(pid: i32, group: i32) -> c_int;
        fn tcsetpgrp(fd: c_int, group: i32) -> c_int;
        fn tcgetattr(fd: c_int, t: *mut [u64; 32]) -> c_int;
        fn tcsetattr(fd: c_int, when: c_int, t: *const [u64; 32]) -> c_int;
        fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        fn waitpid(pid: i32, status: *mut c_int, options: c_int) -> i32;
        fn kill(pid: i32, signal: c_int) -> c_int;
        fn signal(signal: c_int, handler: usize) -> usize;
        fn fork() -> i32;
        fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
    }

    /// The terminal's modes, as they lie in memory (in more room than they need).
    fn modes() -> [u64; 32] {
        let mut t = [0u64; 32];
        assert_eq!(unsafe { tcgetattr(0, &mut t) }, 0, "modes");
        if MAC {
            t[3] &= !0x2000_0000; // PENDIN, which the system itself sets on the way
        }
        t
    }

    pub fn main() {
        match (std::env::var("BK_TERM_ROLE").as_deref(), std::env::var("BK_TERM_CASE")) {
            (Ok("shell"), Ok(case)) => shell(&case),
            (Ok("app"), Ok(case)) => app(&case),
            _ => all(),
        }
    }

    // ---------------------------------------------------------------- the shell

    fn me(role: &str, case: &str) -> Command {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.env("BK_TERM_ROLE", role).env("BK_TERM_CASE", case).env_remove("RUST_BACKTRACE");
        c
    }

    fn to_front(group: i32) {
        unsafe {
            let old = signal(SIGTTOU, 1);
            tcsetpgrp(0, group);
            signal(SIGTTOU, old);
        }
    }

    fn shell(case: &str) {
        let before = modes();
        let mut c = me("app", case);
        unsafe {
            c.pre_exec(|| {
                setpgid(0, 0);
                to_front(std::process::id() as i32);
                Ok(())
            });
        }
        let pid = c.spawn().unwrap().id() as i32;
        loop {
            let mut status = 0;
            if unsafe { waitpid(pid, &mut status, WUNTRACED) } != pid {
                continue;
            }
            let s = ExitStatus::from_raw(status);
            to_front(std::process::id() as i32);
            let same = modes() == before;
            unsafe { tcsetattr(0, 0, &before) };
            if s.stopped_signal().is_none() {
                let how = s.code().map_or(format!("signal {}", s.signal().unwrap_or(-1)), |c| format!("code {c}"));
                println!("[ended by {how}, same: {same}]");
                return;
            }
            println!("[stopped, same: {same}]");
            let mut line = String::new();
            std::io::stdin().lock().read_line(&mut line).unwrap();
            assert_eq!(line.trim(), "fg");
            to_front(pid);
            unsafe { kill(-pid, SIGCONT) };
        }
    }

    // ---------------------------------------------------------------- the programs

    fn open(signal_keys: bool) -> Terminal {
        let mut t = Terminal::open(&TerminalOptions { signal_keys, ..Default::default() }).unwrap();
        write!(t, "READY {}.", std::process::id()).unwrap();
        t
    }

    /// Says everything that happens until `q` is typed.
    fn until_q(t: &mut Terminal) {
        loop {
            match t.wait_raw(Duration::MAX).unwrap() {
                Some(RawEvent::Input(b)) if b == b"q" => return,
                Some(RawEvent::Resized(s)) => write!(t, "SIZE {}x{} {:?}.", s.columns, s.rows, s.pixels).unwrap(),
                Some(e) => write!(t, "{e:?}.").unwrap(),
                None => panic!("nothing, after for ever"),
            }
        }
    }

    fn busy() -> ! {
        loop {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    static RANG: AtomicBool = AtomicBool::new(false);
    extern "C" fn own_handler(_: c_int) {
        RANG.store(true, SeqCst);
    }

    #[allow(unconditional_recursion)]
    fn deeper(n: u64) -> u64 {
        let a = std::hint::black_box([n; 64]);
        deeper(n + 1) + a[(n % 64) as usize]
    }

    fn app(case: &str) {
        match case {
            "plain" => {
                let mut t = open(true);
                until_q(&mut t);
                drop(t);
                println!("AFTER");
            }
            "wait" => {
                let mut t = open(true);
                assert_eq!(t.wait_raw(Duration::ZERO).unwrap(), None);
                let from = Instant::now();
                assert_eq!(t.wait_raw(Duration::from_millis(60)).unwrap(), None);
                assert!(from.elapsed() >= Duration::from_millis(60));
            }
            "twice" => {
                let t = open(true);
                let e = Terminal::open(&TerminalOptions::default()).unwrap_err();
                assert_eq!(e.kind, ErrorKind::Invalid);
                drop(t);
                let mut t = open(true);
                until_q(&mut t);
            }
            "exit" => {
                let _t = open(true);
                std::process::exit(3);
            }
            "panic" => {
                let _t = open(true);
                panic!("the kiln is too hot");
            }
            "panic_caught" => {
                let mut t = open(true);
                let _ = std::panic::catch_unwind(|| panic!("a small one"));
                until_q(&mut t);
            }
            "panic_elsewhere" => {
                let mut t = open(true);
                let other = std::thread::Builder::new().name("stoker".into());
                let _ = other.spawn(|| panic!("out of wood")).unwrap().join();
                write!(t, "STILL HERE.").unwrap();
                until_q(&mut t);
            }
            "busy" => {
                let _t = open(true);
                busy();
            }
            "stop" => {
                let mut t = open(true);
                std::thread::sleep(Duration::from_millis(300)); // stopped and continued while it does not wait
                until_q(&mut t);
            }
            "keys" => {
                let mut t = open(false);
                until_q(&mut t);
            }
            "suspend" => {
                let mut t = open(false);
                t.suspend().unwrap();
                write!(t, "ON AGAIN.").unwrap();
                until_q(&mut t);
            }
            "own_handler" => {
                unsafe { signal(SIGINT, own_handler as extern "C" fn(c_int) as usize) };
                let mut t = open(true);
                while !RANG.load(SeqCst) {
                    t.wait_raw(Duration::from_millis(20)).unwrap();
                }
                write!(t, "MINE.").unwrap();
                until_q(&mut t);
            }
            "fault" => {
                let _t = open(true);
                unsafe { std::hint::black_box(8 as *mut u8).write_volatile(1) };
            }
            "abort" => {
                let _t = open(true);
                std::process::abort();
            }
            "overflow" => {
                let _t = open(true);
                println!("{}", deeper(1));
            }
            "run" => {
                let mut t = open(true);
                let mut sh = |script: &str| t.run(Command::new("sh").args(["-c", script])).unwrap().code();
                assert_eq!(sh("case $(stty -a) in *-icanon*) exit 1;; *) echo COOKED;; esac"), Some(0));
                let wait = "trap 'echo TRAPPED; exit 7' INT; echo RUNNING; while :; do sleep 0.05; done";
                assert_eq!(sh(wait), Some(7));
                assert_eq!(t.run(&mut Command::new("/no/such/program")).unwrap_err().kind, ErrorKind::Io);
                assert_eq!(t.outside(|| 5).unwrap(), 5);
                write!(t, "INSIDE.").unwrap();
                until_q(&mut t);
            }
            "fork" => {
                let mut t = open(true);
                match unsafe { fork() } {
                    0 => {
                        assert_eq!(t.send(b"x").unwrap_err().kind, ErrorKind::Invalid);
                        std::process::exit(0);
                    }
                    child => assert_eq!(unsafe { waitpid(child, &mut 0, 0) }, child),
                }
                write!(t, "CHILD GONE.").unwrap();
                until_q(&mut t);
            }
            "piped" => {
                let mut c = me("app", "plain");
                let out = c.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap().wait_with_output().unwrap();
                assert_eq!((out.status.code(), &out.stdout[..]), (Some(0), &b"AFTER\n"[..]));
            }
            "gone" => {
                unsafe { signal(SIGHUP, 1) };
                let mut t = open(true);
                let told = loop {
                    match t.wait_raw(Duration::MAX) {
                        Ok(Some(RawEvent::Ended)) => break "ended".to_string(),
                        Ok(e) => write!(t, "{e:?}.").unwrap(),
                        Err(e) => break e.to_string(),
                    }
                };
                drop(t);
                std::fs::write(std::env::var("BK_TERM_REPORT").unwrap(), told).unwrap();
            }
            "flood" => {
                let mut t = open(true);
                loop {
                    t.send(&[b'.'; 4096]).unwrap();
                }
            }
            "none" => {
                let e = Terminal::open(&TerminalOptions::default()).unwrap_err();
                println!("{:?}", e.kind);
            }
            _ => panic!("no such case: {case}"),
        }
    }

    // ---------------------------------------------------------------- the test

    fn resize(main: &File, columns: u16, rows: u16) {
        let w = [rows, columns, columns * 8, rows * 16];
        assert_eq!(unsafe { ioctl(main.as_raw_fd(), TIOCSWINSZ, w.as_ptr()) }, 0);
    }

    /// A terminal with the shell in it.
    struct Pty {
        main: File,
        shell: std::process::Child,
        seen: Arc<Mutex<Vec<u8>>>,
        /// Nothing is read from it while this is set.
        deaf: Arc<AtomicBool>,
        /// Set while the program writes something: the reader lets go of the terminal then.
        shut: Arc<AtomicBool>,
        /// The programs' side, kept open so that nothing they wrote last is lost when they end.
        inner: File,
    }

    impl Pty {
        fn start(case: &str, set: impl FnOnce(&mut Command)) -> Pty {
            // `ptsname`'s answer is shared, and no other case's shell may be started between opening a terminal and
            // marking it as ours alone: it would keep it open.
            static ONE: Mutex<()> = Mutex::new(());
            let _one = ONE.lock().unwrap_or_else(|p| p.into_inner());
            let (main, inner) = unsafe {
                let fd = posix_openpt(O_RDWR | O_NOCTTY);
                assert!(fd >= 0 && grantpt(fd) == 0 && unlockpt(fd) == 0, "no pseudo-terminal");
                fcntl(fd, F_SETFD, FD_CLOEXEC);
                let name = CStr::from_ptr(ptsname(fd)).to_str().unwrap().to_string();
                use std::os::unix::fs::OpenOptionsExt;
                let inner = File::options().read(true).write(true).custom_flags(O_NOCTTY).open(name).unwrap();
                (File::from_raw_fd(fd), inner)
            };
            let mut c = me("shell", case);
            c.env("TERM", "xterm-256color").current_dir(std::env::temp_dir());
            let end = || Stdio::from(inner.try_clone().unwrap());
            c.stdin(end()).stdout(end()).stderr(end());
            unsafe {
                c.pre_exec(|| {
                    // (started in the background, the test has some of these ignored, and so would all below it)
                    for s in [SIGHUP, SIGINT, SIGQUIT, SIGTERM] {
                        signal(s, 0);
                    }
                    setsid();
                    ioctl(0, TIOCSCTTY, 0 as c_int);
                    Ok(())
                });
            }
            set(&mut c);
            resize(&main, 100, 30);
            let p = Pty {
                main,
                shell: c.spawn().unwrap(),
                seen: Arc::default(),
                deaf: Arc::default(),
                shut: Arc::default(),
                inner,
            };
            let (mut from, seen) = (p.main.try_clone().unwrap(), p.seen.clone());
            let (deaf, shut) = (p.deaf.clone(), p.shut.clone());
            std::thread::spawn(move || {
                let mut b = [0; 1024];
                while !shut.load(SeqCst) {
                    while deaf.load(SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    match from.read(&mut b) {
                        Ok(n) if n > 0 => seen.lock().unwrap().extend(&b[..n]),
                        _ => return,
                    }
                }
            });
            p
        }

        fn keys(&mut self, b: &str) {
            self.main.write_all(b.as_bytes()).unwrap();
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
        }

        /// Waits until the terminal was sent `what`, and gives all it was sent.
        fn sees(&self, what: &str) -> String {
            let from = Instant::now();
            loop {
                let t = self.text();
                if t.contains(what) {
                    return t;
                }
                assert!(from.elapsed() < LIMIT, "waited for {what:?}, got {t:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Waits for the program, and gives its process.
        fn ready(&self) -> i32 {
            self.sees("READY ");
            let t = self.sees(".");
            let t = t.split("READY ").nth(1).unwrap();
            t.split('.').next().unwrap().parse().unwrap()
        }

        /// Waits for the end, which has to be this one with the terminal as it was, and gives all that was sent.
        fn ends(&mut self, how: &str) -> String {
            let t = self.sees("[ended by ");
            let t = if t.contains("]\r\n") { t } else { self.sees("same: ") };
            self.sees(&format!("[ended by {how}, same: true]"));
            assert!(self.shell.wait().unwrap().success());
            let (on, off) = (t.matches(ENTER).count(), t.matches(LEAVE).count());
            assert!(on == off && on > 0, "set up {on} times, put back {off} times: {t:?}");
            assert!(t.rfind(ENTER) < t.rfind(LEAVE));
            t
        }
    }

    impl Drop for Pty {
        fn drop(&mut self) {
            unsafe { kill(self.shell.id() as i32, SIGKILL) };
            let _ = self.shell.wait();
        }
    }

    const ENTER: &str = "\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l";
    const LEAVE: &str = "\x1b\\\x1b[m\x1b[?25h\x1b[?1049l";

    fn start(case: &str) -> (Pty, i32) {
        let p = Pty::start(case, |_| {});
        let pid = p.ready();
        (p, pid)
    }

    /// What was shown after the terminal was put back for the last time.
    fn after(t: &str) -> &str {
        &t[t.rfind(LEAVE).unwrap() + LEAVE.len()..]
    }

    type Case = (&'static str, fn());

    const CASES: &[Case] = &[
        ("keys, sizes and the ordinary end", || {
            let (mut p, _) = start("plain");
            p.keys("a");
            p.sees("Input([97]).");
            resize(&p.main, 90, 20);
            p.sees("SIZE 90x20 Some([720, 320]).");
            p.keys("\r"); // (as it is, not turned into a line feed)
            p.sees("Input([13]).");
            p.keys("q");
            assert!(after(&p.ends("code 0")).starts_with("AFTER\r\n"));
        }),
        ("waiting for a while", || {
            start("wait").0.ends("code 0");
        }),
        ("one at a time, and again", || {
            let (mut p, _) = start("twice");
            p.keys("q");
            assert_eq!(p.ends("code 0").matches(ENTER).count(), 2);
        }),
        ("exit", || {
            start("exit").0.ends("code 3");
        }),
        ("a panic, with its message readable", || {
            let t = start("panic").0.ends("code 101");
            assert!(after(&t).contains("the kiln is too hot"), "{t:?}");
        }),
        ("a panic that is caught", || {
            let (mut p, _) = start("panic_caught");
            p.sees("a small one");
            p.sees("Resumed.");
            p.keys("q");
            p.ends("code 0");
        }),
        ("another thread's panic is shown at the end", || {
            let (mut p, _) = start("panic_elsewhere");
            assert!(!p.sees("STILL HERE.").contains("out of wood"));
            p.keys("q");
            let t = p.ends("code 0");
            assert!(after(&t).contains("'stoker'") && after(&t).contains("out of wood"), "{t:?}");
            assert_eq!(t.matches(ENTER).count(), 1);
        }),
        ("Ctrl+C while busy", || {
            let (mut p, _) = start("busy");
            p.keys("\x03");
            p.ends(&format!("signal {SIGINT}"));
        }),
        ("Ctrl+\\ while busy", || {
            let (mut p, _) = start("busy");
            p.keys("\x1c");
            p.ends(&format!("signal {SIGQUIT}"));
        }),
        ("SIGTERM and SIGHUP", || {
            for s in [SIGTERM, SIGHUP] {
                let (mut p, pid) = start("busy");
                unsafe { kill(pid, s) };
                p.ends(&format!("signal {s}"));
            }
        }),
        ("a crash", || {
            let t = start("fault").0.ends(&format!("signal {SIGSEGV}"));
            assert_eq!(t.matches(LEAVE).count(), 1);
        }),
        ("abort", || {
            start("abort").0.ends(&format!("signal {SIGABRT}"));
        }),
        ("a stack that overflows, with Rust's message", || {
            let t = start("overflow").0.ends(&format!("signal {SIGABRT}"));
            assert!(after(&t).contains("overflowed its stack"), "{t:?}");
        }),
        ("Ctrl+Z and fg", || {
            let (mut p, _) = start("stop");
            p.keys("\x1a");
            p.sees("[stopped, same: true]");
            p.keys("fg\n");
            p.sees("Resumed.");
            p.keys("a");
            p.sees("Input([97]).");
            p.keys("q");
            assert_eq!(p.ends("code 0").matches(ENTER).count(), 2);
        }),
        ("stopped by a signal that cannot be caught", || {
            let (mut p, pid) = start("plain");
            unsafe { kill(pid, SIGSTOP) };
            p.sees("[stopped, same: false]");
            p.keys("fg\n"); // (the shell has put its own modes back)
            p.sees("Resumed.");
            p.keys("a");
            p.sees("Input([97]).");
            p.keys("q");
            p.sees("[ended by code 0, same: true]");
        }),
        ("modes changed by someone else", || {
            let (mut p, _) = start("plain");
            let mut c = Command::new("stty"); // (from outside, as a shell that the program does not hear of)
            assert!(c
                .args(["icanon", "echo", "icrnl"])
                .stdin(p.inner.try_clone().unwrap())
                .status()
                .unwrap()
                .success());
            resize(&p.main, 90, 20); // (which wakes it)
            p.sees("Resumed.");
            p.keys("\r");
            p.sees("Input([13]).");
            p.keys("q");
            p.sees("[ended by code 0, same: true]");
        }),
        ("ended while stopped", || {
            let (mut p, pid) = start("busy");
            p.keys("\x1a");
            p.sees("[stopped, same: true]");
            unsafe { kill(pid, SIGTERM) };
            p.keys("fg\n");
            p.ends(&format!("signal {SIGTERM}"));
        }),
        ("Ctrl+C, Ctrl+\\ and Ctrl+Z as keys", || {
            let (mut p, _) = start("keys");
            for (k, n) in [("\x03", 3), ("\x1c", 28), ("\x1a", 26), ("\x16", 22), ("\x0f", 15), ("\x13", 19)] {
                p.keys(k);
                p.sees(&format!("Input([{n}])."));
            }
            p.keys("q");
            p.ends("code 0");
        }),
        ("suspend", || {
            let (mut p, _) = start("suspend");
            p.sees("[stopped, same: true]");
            p.keys("fg\n");
            p.sees("ON AGAIN.");
            p.keys("q");
            p.ends("code 0");
        }),
        ("an app's own Ctrl+C", || {
            let (mut p, _) = start("own_handler");
            p.keys("\x03");
            p.sees("MINE.");
            p.keys("q");
            p.ends("code 0");
        }),
        ("another program run from it", || {
            let (mut p, _) = start("run");
            p.sees("COOKED");
            p.sees("RUNNING");
            p.keys("\x03");
            p.sees("TRAPPED");
            p.sees("INSIDE.");
            p.keys("q");
            p.ends("code 0");
        }),
        ("a forked process leaves it alone", || {
            let (mut p, _) = start("fork");
            assert!(!p.sees("CHILD GONE.").contains(LEAVE));
            p.keys("q");
            p.ends("code 0");
        }),
        ("input and output that are not the terminal", || {
            let (mut p, _) = start("piped");
            p.keys("a");
            p.sees("Input([97]).");
            p.keys("q");
            p.ends("code 0");
        }),
        ("a terminal that is closed", || {
            let report = std::env::temp_dir().join(format!("bk_term_gone_{}", std::process::id()));
            let mut p = Pty::start("gone", |c| {
                c.env("BK_TERM_REPORT", &report);
            });
            let pid = p.ready();
            p.shut.store(true, SeqCst);
            p.keys("a");
            while Arc::strong_count(&p.seen) > 1 {
                std::thread::sleep(Duration::from_millis(5));
            }
            p.main = File::open("/dev/null").unwrap(); // the window is closed
            let from = Instant::now();
            while !report.exists() && from.elapsed() < LIMIT {
                std::thread::sleep(Duration::from_millis(10));
            }
            let told = std::fs::read_to_string(&report);
            unsafe { kill(pid, SIGKILL) };
            let _ = std::fs::remove_file(&report);
            assert_eq!(told.unwrap(), "ended");
        }),
        ("ended while the terminal takes nothing", || {
            let (mut p, pid) = start("flood");
            p.deaf.store(true, SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            unsafe { kill(pid, SIGTERM) };
            let from = Instant::now();
            while unsafe { kill(pid, 0) } == 0 {
                assert!(from.elapsed() < Duration::from_secs(10), "it waits for the terminal for ever");
                std::thread::sleep(Duration::from_millis(10));
            }
            p.deaf.store(false, SeqCst);
            p.sees(&format!("[ended by signal {SIGTERM}, same: true]"));
            p.shell.wait().unwrap();
        }),
        ("no terminal, and one without control sequences", || {
            let mut c = me("app", "none");
            unsafe {
                c.pre_exec(|| {
                    setsid();
                    Ok(())
                });
            }
            c.env("TERM", "xterm").stdin(Stdio::null());
            assert_eq!(c.output().unwrap().stdout, b"Unsupported\n");
            let p = Pty::start("none", |c| {
                c.env("TERM", "dumb");
            });
            p.sees("Unsupported");
        }),
    ];

    fn all() {
        // (what libtest would be given: a part of a name; flags are for it alone)
        let only: Vec<String> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).collect();
        let cases = CASES.iter().filter(|c| only.is_empty() || only.iter().any(|o| c.0.contains(o)));
        let running: Vec<_> = cases.map(|&(name, f)| (name, std::thread::spawn(f))).collect();
        let n = running.len();
        let failed: Vec<&str> = running
            .into_iter()
            .filter_map(|(name, t)| {
                let ok = t.join().is_ok();
                println!("term_session: {name}: {}", if ok { "ok" } else { "FAILED" });
                (!ok).then_some(name)
            })
            .collect();
        println!("term_session: {} passed, {} failed", n - failed.len(), failed.len());
        if !failed.is_empty() {
            println!("term_session: failed: {}", failed.join("; "));
            std::process::exit(1);
        }
    }
}
