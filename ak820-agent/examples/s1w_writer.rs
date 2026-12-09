//! S1-W (plans/FIRMWARE-UPDATE-WINDOWS-HANDOFF.md): does a process the
//! agent's scheduled task starts outlive the task being torn down? The
//! Mac's S1 asked the same of launchd (history/firmware-s1-launchd-20261208/).
//!
//! ```text
//! cargo build --release --example s1w_writer
//! target\release\examples\s1w_writer.exe drive DIR MODE TEARDOWN [SECS]
//! ```
//!
//! `drive` registers a scratch task, `\AK820-S1W-probe`, with the agent
//! task's own settings (`task::task_xml`: interactive token, no time limit,
//! IgnoreNew, restart on failure), whose action is this program's `parent`.
//! The parent records its job (whether it's in one, and the job's limit
//! flags), starts a `child` with MODE's creation flags, and then idles as
//! the agent does. The child is the harmless writer: it records its own
//! job, ticks once a second for SECS, then writes its result. Nothing is
//! opened but files in DIR.
//!
//! MODE: `plain` (no flags), `breakaway` (CREATE_BREAKAWAY_FROM_JOB),
//! `detached` (DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP), `both`, `nowindow`
//! (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP, what the agent will use).
//! TEARDOWN, two seconds after the child's first tick: `stop`
//! (IRegisteredTask::Stop, what the app's Off and an End do), `kill`
//! (TerminateProcess on the parent: a crash), `reregister` (Stop, delete,
//! register and start: the app's Off then On).
//!
//! The verdict: the child alive after the teardown (same PID and creation
//! time), ticking on, and its result written. The scratch task is deleted at
//! the end.

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
fn main() {
    imp::main()
}

#[cfg(windows)]
mod imp {
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use ak820_agent::platform::windows::{identity, task};
    use windows::Win32::System::JobObjects::{
        IsProcessInJob, JobObjectExtendedLimitInformation, QueryInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, PROCESS_CREATION_FLAGS,
    };

    const NAME: &str = "AK820-S1W-probe";

    fn now_ms() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
    }

    /// This process's job: (in a job, the job's LimitFlags, an error).
    fn own_job() -> String {
        let mut in_job = windows::core::BOOL(0);
        let r = unsafe { IsProcessInJob(GetCurrentProcess(), None, &mut in_job) };
        if let Err(e) = r {
            return format!("\"in_job\": null, \"job_error\": \"IsProcessInJob: {e}\"");
        }
        if !in_job.as_bool() {
            return "\"in_job\": false".into();
        }
        // A null handle asks about the calling process's own job.
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut got = 0u32;
        let q = unsafe {
            QueryInformationJobObject(
                None,
                JobObjectExtendedLimitInformation,
                &mut info as *mut _ as *mut _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                Some(&mut got),
            )
        };
        match q {
            Ok(()) => {
                let f = info.BasicLimitInformation.LimitFlags.0;
                let names: Vec<&str> = [
                    (0x0000_0800, "BREAKAWAY_OK"),
                    (0x0000_1000, "SILENT_BREAKAWAY_OK"),
                    (0x0000_2000, "KILL_ON_JOB_CLOSE"),
                    (0x0000_0400, "DIE_ON_UNHANDLED_EXCEPTION"),
                    (0x0000_0008, "ACTIVE_PROCESS"),
                    (0x0000_0004, "JOB_TIME"),
                    (0x0000_0100, "PROCESS_MEMORY"),
                    (0x0000_0200, "JOB_MEMORY"),
                ]
                .iter()
                .filter(|(b, _)| f & b != 0)
                .map(|(_, n)| *n)
                .collect();
                format!("\"in_job\": true, \"limit_flags\": \"0x{f:08x}\", \"limits\": {names:?}")
            }
            Err(e) => format!("\"in_job\": true, \"job_error\": \"QueryInformationJobObject: {e}\""),
        }
    }

    fn write(p: &Path, s: &str) {
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, s).unwrap();
        std::fs::rename(&tmp, p).unwrap();
    }

    fn flags(mode: &str) -> PROCESS_CREATION_FLAGS {
        match mode {
            "plain" => PROCESS_CREATION_FLAGS(0),
            "breakaway" => CREATE_BREAKAWAY_FROM_JOB,
            "detached" => DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            "both" => CREATE_BREAKAWAY_FROM_JOB | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            "nowindow" => CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
            _ => panic!("MODE: plain, breakaway, detached, both or nowindow"),
        }
    }

    fn parent(dir: &Path, mode: &str, secs: u64) {
        let me = std::process::id();
        write(
            &dir.join("parent.json"),
            &format!("{{\"pid\": {me}, \"created\": {}, \"session\": {:?}, {}}}\n", identity::own_created().unwrap_or(0), identity::Proc::open(me).ok().and_then(|p| p.session()), own_job()),
        );
        let exe = std::env::current_exe().unwrap();
        let log = std::fs::File::create(dir.join("child.out")).unwrap();
        let err = log.try_clone().unwrap();
        let spawned = Command::new(&exe)
            .args(["child".as_ref(), dir.as_os_str(), secs.to_string().as_ref()])
            .stdin(Stdio::null())
            .stdout(log)
            .stderr(err)
            .creation_flags(flags(mode).0)
            .spawn();
        match spawned {
            Ok(c) => write(&dir.join("spawned.json"), &format!("{{\"ok\": true, \"mode\": \"{mode}\", \"child\": {}}}\n", c.id())),
            Err(e) => write(&dir.join("spawned.json"), &format!("{{\"ok\": false, \"mode\": \"{mode}\", \"error\": \"{e}\"}}\n")),
        }
        // Idle as the agent does, until the teardown.
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn child(dir: &Path, secs: u64) {
        let me = std::process::id();
        write(
            &dir.join("child.json"),
            &format!("{{\"pid\": {me}, \"created\": {}, \"session\": {:?}, {}}}\n", identity::own_created().unwrap_or(0), identity::Proc::open(me).ok().and_then(|p| p.session()), own_job()),
        );
        let mut ticks = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("ticks.log")).unwrap();
        for i in 1..=secs {
            std::thread::sleep(Duration::from_secs(1));
            let _ = writeln!(ticks, "{i} {}", now_ms());
            let _ = ticks.flush();
        }
        write(&dir.join("child-result.json"), &format!("{{\"pid\": {me}, \"ticks\": {secs}, \"ended_ms\": {}}}\n", now_ms()));
    }

    fn read(p: &Path) -> Option<String> {
        std::fs::read_to_string(p).ok()
    }

    fn wait_for(p: &Path, within: Duration) -> Option<String> {
        let until = Instant::now() + within;
        while Instant::now() < until {
            if let Some(s) = read(p) {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    fn field(json: &str, name: &str) -> Option<u64> {
        let at = json.find(&format!("\"{name}\": "))? + name.len() + 4;
        json[at..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    }

    fn drive(dir: &Path, mode: &str, teardown: &str, secs: u64) {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        let user = identity::user_sid().expect("the user's SID");
        let exe = std::env::current_exe().unwrap();
        let args = format!("parent \"{}\" {mode} {secs}", dir.display());
        let wd = exe.parent().unwrap().display().to_string();
        let xml = task::task_xml(&task::Definition {
            description: "AK820 S1-W probe (scratch; safe to delete)",
            user: &user,
            command: &exe.display().to_string(),
            arguments: &args,
            working_directory: &wd,
        });
        let say = |s: &str| println!("{:>8} {s}", now_ms() % 100_000_000);
        task::register_in(task::ROOT, NAME, &xml).expect("register the probe");
        task::start(task::ROOT, NAME).expect("start the probe");
        say("probe task started");
        let parent = wait_for(&dir.join("parent.json"), Duration::from_secs(15)).expect("the parent's record");
        say(&format!("parent: {}", parent.trim()));
        let spawned = wait_for(&dir.join("spawned.json"), Duration::from_secs(15)).expect("the spawn's record");
        say(&format!("spawned: {}", spawned.trim()));
        let verdict = if spawned.contains("\"ok\": false") {
            "SPAWN FAILED".to_string()
        } else {
            let child = wait_for(&dir.join("child.json"), Duration::from_secs(15)).expect("the child's record");
            say(&format!("child: {}", child.trim()));
            let (cpid, ccreated) = (field(&child, "pid").unwrap() as u32, field(&child, "created").unwrap());
            let held = identity::Proc::open(cpid).expect("open the child");
            assert_eq!(held.created(), Some(ccreated), "the child's creation time");
            wait_for(&dir.join("ticks.log"), Duration::from_secs(5)).expect("a first tick");
            std::thread::sleep(Duration::from_secs(2));
            let ppid = field(&parent, "pid").unwrap() as u32;
            let p = identity::Proc::open(ppid).expect("open the parent");
            say(&format!("teardown: {teardown}"));
            let torn_at = now_ms();
            match teardown {
                "stop" => task::stop(task::ROOT, NAME).expect("stop"),
                "kill" => p.terminate().expect("terminate the parent"),
                "reregister" => {
                    task::stop(task::ROOT, NAME).expect("stop");
                    let _ = task::wait_stopped(task::ROOT, NAME, Duration::from_secs(15));
                    task::delete(task::ROOT, NAME).expect("delete");
                    task::register_in(task::ROOT, NAME, &task::task_xml(&task::Definition {
                        description: "AK820 S1-W probe (scratch; safe to delete)",
                        user: &user,
                        command: r"C:\Windows\System32\cmd.exe",
                        arguments: "/c rem reregistered",
                        working_directory: r"C:\Windows\System32",
                    }))
                    .expect("register again");
                    task::start(task::ROOT, NAME).expect("start again");
                }
                _ => panic!("TEARDOWN: stop, kill or reregister"),
            }
            let parent_gone = p.wait(Duration::from_secs(20));
            say(&format!("parent gone: {parent_gone}"));
            std::thread::sleep(Duration::from_secs(1));
            let child_alive = !held.exited();
            say(&format!("child alive 1 s after the parent went: {child_alive}"));
            let result = wait_for(&dir.join("child-result.json"), Duration::from_secs(secs + 10));
            let ticks = read(&dir.join("ticks.log")).unwrap_or_default();
            let after = ticks.lines().filter(|l| l.split(' ').nth(1).and_then(|t| t.parse::<u128>().ok()).is_some_and(|t| t > torn_at + 1500)).count();
            say(&format!("ticks after the teardown: {after}; result: {}", result.as_deref().map_or("none", str::trim)));
            if !parent_gone {
                "PARENT NOT TORN DOWN".into()
            } else if child_alive && result.is_some() && after > 0 {
                "SURVIVED".into()
            } else {
                format!("KILLED (alive after: {child_alive}, ticks after: {after}, result: {})", result.is_some())
            }
        };
        let _ = task::stop(task::ROOT, NAME);
        let _ = task::wait_stopped(task::ROOT, NAME, Duration::from_secs(15));
        task::delete(task::ROOT, NAME).expect("delete the probe");
        println!("S1-W mode={mode} teardown={teardown}: {verdict}");
    }

    pub fn main() {
        let a: Vec<String> = std::env::args().collect();
        let arg = |i: usize| a.get(i).map(String::as_str).unwrap_or("");
        match arg(1) {
            "parent" => parent(&PathBuf::from(arg(2)), arg(3), arg(4).parse().unwrap()),
            "child" => child(&PathBuf::from(arg(2)), arg(3).parse().unwrap()),
            "drive" => drive(&PathBuf::from(arg(2)), arg(3), arg(4), arg(5).parse().unwrap_or(20)),
            _ => eprintln!("s1w_writer drive DIR MODE TEARDOWN [SECS]"),
        }
    }
}
