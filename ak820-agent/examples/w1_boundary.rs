//! W1's completion boundary (plans/WINDOWS-INSTALLER-PLAN.md, "Spikes"; codex,
//! the Windows app's second verify, the contracts table): can a Task
//! Scheduler request land after the process that made it was killed, and
//! can it land after a later request from another process succeeded?
//!
//! ```text
//! cargo run --release --example w1_boundary -- [ROUNDS [WINDOW_US]]
//! ```
//!
//! Each round, for each operation (register, enable/disable, delete):
//! a child process is told the operation, prints `go` and makes the call
//! (one COM call into the Schedule service); the parent kills it at a random
//! moment 0-40 ms after `go`, waits for it to be gone, then makes the
//! opposite request itself and, after its success, watches the task for two
//! seconds. A child's request landing after the parent's is a **late
//! landing**: the boundary is not the caller's exit. A child killed before
//! it printed `done` whose request is seen afterwards is a **completion after
//! death** (the request was already the service's).
//!
//! The scratch task, `\AK820-W1-probe`, runs `cmd.exe /c rem` at logon if
//! ever left behind; it is deleted at the end.

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
fn main() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use ak820_agent::platform::windows::{identity, task};

    const NAME: &str = "AK820-W1-probe";
    let user = identity::user_sid().expect("the user's SID");
    let xml = |args: &str| {
        task::task_xml(&task::Definition {
            description: "AK820 W1 probe (scratch; safe to delete)",
            user: &user,
            command: r"C:\Windows\System32\cmd.exe",
            arguments: args,
            working_directory: r"C:\Windows\System32",
        })
    };
    // what the task holds now: None (absent), or (arguments, enabled)
    let state = || -> Option<(String, bool)> {
        task::facts(task::ROOT, NAME).expect("reading the task").map(|f| {
            let args = match f.actions.first() {
                Some(task::Action::Exec { arguments, .. }) => arguments.clone(),
                _ => String::new(),
            };
            (args, f.enabled)
        })
    };

    let args: Vec<String> = std::env::args().collect();
    // ── the child: one request, announced ──
    if args.get(1).map(String::as_str) == Some("child") {
        let op = args[2].as_str();
        let mut out = std::io::stdout();
        // the COM apartment and the service connection before `go`, so the
        // kill lands on the request itself, not on start-up
        let _ = task::facts(task::ROOT, NAME);
        writeln!(out, "go").unwrap();
        out.flush().unwrap();
        let r = match op {
            "register" => task::register_in(task::ROOT, NAME, &xml("/c rem child")),
            "disable" => task::set_enabled(task::ROOT, NAME, false),
            "delete" => task::delete(task::ROOT, NAME),
            _ => Err("unknown op".into()),
        };
        writeln!(out, "done {r:?}").unwrap();
        out.flush().unwrap();
        return;
    }

    let rounds: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(60);
    // the kill's latest moment after `go`, in microseconds: smaller aims
    // more kills inside the request itself
    let window_us: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(40_000);
    let me = std::env::current_exe().unwrap();
    let mut seed = std::process::id() as u64 ^ 0x9e37_79b9_7f4a_7c15;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    println!("op        rounds  child done  killed first  landed after death  LATE landings");
    for op in ["register", "disable", "delete"] {
        let (mut done, mut killed, mut after_death, mut late) = (0, 0, 0, 0);
        for _ in 0..rounds {
            // the starting state, and what the parent's request makes it
            task::register_in(task::ROOT, NAME, &xml("/c rem parent")).expect("setting up");
            task::set_enabled(task::ROOT, NAME, true).expect("setting up");
            let mut child = Command::new(&me).args(["child", op]).stdout(Stdio::piped()).spawn().expect("spawning");
            let mut reader = BufReader::new(child.stdout.take().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).expect("the child's go");
            assert_eq!(line.trim(), "go");
            let delay = Duration::from_micros(rand() % window_us.max(1));
            let t = Instant::now();
            while t.elapsed() < delay {
                std::hint::spin_loop();
            }
            let _ = child.kill();
            let _ = child.wait();
            let mut rest = String::new();
            let _ = std::io::Read::read_to_string(&mut reader, &mut rest);
            let finished = rest.contains("done");
            if finished {
                done += 1;
            } else {
                killed += 1;
            }
            // Did the child's request land at all (before the parent acts)?
            let child_effect = |s: &Option<(String, bool)>| match op {
                "register" => s.as_ref().is_some_and(|(a, _)| a.contains("child")),
                "disable" => s.as_ref().is_some_and(|(_, e)| !e),
                _ => s.is_none(),
            };
            if !finished && child_effect(&state()) {
                after_death += 1;
            }
            // The parent's opposite request, then two seconds of watching
            // for the child's to appear on top of it.
            match op {
                "register" => task::register_in(task::ROOT, NAME, &xml("/c rem parent2")).expect("parent register"),
                "disable" => task::set_enabled(task::ROOT, NAME, true).expect("parent enable"),
                _ => task::register_in(task::ROOT, NAME, &xml("/c rem parent2")).expect("parent re-register"),
            }
            let watch = Instant::now();
            while watch.elapsed() < Duration::from_secs(2) {
                if child_effect(&state()) {
                    late += 1;
                    println!("  LATE: {op} landed {} ms after the parent's request", watch.elapsed().as_millis());
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        println!("{op:<9} {rounds:>6}  {done:>10}  {killed:>12}  {after_death:>18}  {late:>13}");
    }
    let _ = task::delete(task::ROOT, NAME);
}
