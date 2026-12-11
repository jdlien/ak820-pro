//! `ak820 firmware ...`, the Mac's and Windows': backups and restores of the
//! keymap, the lighting and the settings (F1 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`), and the update itself from the terminal,
//! on the same core the agent runs (F2). The platform's own calls are
//! `crate::platform::fw`'s.

use std::process::ExitCode;

use crate::platform::fw as plat;

// ---- Firmware updates' backups (plans/FIRMWARE-UPDATE-PLAN.md, F1) --------


/// `--anyway` and, for a restore, `--any-port`.
fn firmware_flags(flags: &[&str], restore: bool) -> Result<(bool, bool), String> {
    let (mut anyway, mut any_port) = (false, false);
    for f in flags {
        match *f {
            "--anyway" => anyway = true,
            "--any-port" if restore => any_port = true,
            other => return Err(format!("firmware: unknown flag {other}")),
        }
    }
    Ok((anyway, any_port))
}

/// The board lock, held for the command's life: an update in progress, or
/// another backup or restore, refuses this one.
pub(crate) fn board_lock() -> Result<plat::BoardLock, String> {
    let lock = plat::take_board_waiting(std::time::Duration::from_secs(3))?
        .ok_or_else(|| {
            "the keyboard stayed busy for 3 s (an update, a backup or a restore, or another ak820 command using it): try again when it's done"
                .to_string()
        })?;
    // Another account's update may be between its flash and its restore:
    // checked under the lock, so it can't begin between the look and the use.
    if let Some(why) = plat::other_account_updating()? {
        return Err(why);
    }
    // An update that stopped unfinished, held or unreadable owns the board
    // even with nobody holding the lock.
    let root = plat::state_dir().join("firmware");
    let blockers = crate::firmware::txn::blockers(&root)?;
    if let Some((id, why)) = blockers.first() {
        return Err(format!("the firmware update {id} in {} is unfinished ({why}): settle it in AK820 Agent first", root.display()));
    }
    Ok(lock)
}

/// The one keyboard on USB: its handle, the location that handle was opened
/// at, and its build token, all from the same handle.
pub(crate) fn the_keyboard() -> Result<(String, plat::Device, u32), String> {
    use crate::firmware::pipeline::Board;
    let n = plat::listed().len();
    if n != 1 {
        return Err(format!("exactly one keyboard on USB, please: found {n}"));
    }
    let dev = plat::open_board().map_err(|e| e.to_string())?;
    let location = dev.location()?;
    let token = crate::firmware::pipeline::read_token(&dev)?;
    Ok((location, dev, token))
}

fn local_stamp() -> String {
    crate::logfile::stamp(&plat::SystemHost)
}

pub fn save_vivid_ripples() -> Result<(), String> {
    let _lock = board_lock()?;
    let (_, dev, _) = the_keyboard()?;
    crate::firmware::lighting::save_vivid_ripples(&dev)?;
    println!("Vivid Rainbow Ripples saved to the keyboard.");
    Ok(())
}

pub fn firmware_backup(dir: &str, flags: &[&str]) -> Result<(), String> {
    use crate::firmware::backup;
    plat::no_agent_running(firmware_flags(flags, false)?.0)?;
    let _lock = board_lock()?;
    let (location, dev, token) = the_keyboard()?;
    let set = backup::take(&dev, &local_stamp(), token, &location)?;
    backup::publish(std::path::Path::new(dir), &set)?;
    println!("backed up build 0x{token:08x} at USB location {location} -> {dir}");
    println!("  keymap: {} layers, {} bytes; knob mapped on {} layers", set.keymap.layers, set.keymap.keymap.len(), set.keymap.encoders.len());
    println!("  lighting: {}", set.lighting);
    println!("  profiles: {}", set.set.profiles);
    Ok(())
}

/// How a restore ended short of whole: exit 3 (the macros didn't fit, as
/// `ak820keymap.py` exits) or 4 (the profiles or live settings weren't
/// restored, as `ak820profiles.py` exits; what's left is said).
enum Partial {
    MacrosSkipped,
    Profiles(String),
}

pub fn firmware_restore_main(dir: &str, flags: &[&str]) -> ExitCode {
    match firmware_restore(dir, flags) {
        Ok(None) => ExitCode::SUCCESS,
        Ok(Some(Partial::MacrosSkipped)) => {
            eprintln!("partial: the macros didn't fit this firmware; they stay in {dir}");
            ExitCode::from(3)
        }
        Ok(Some(Partial::Profiles(why))) => {
            eprintln!("partial: {why}");
            ExitCode::from(4)
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn firmware_restore(dir: &str, flags: &[&str]) -> Result<Option<Partial>, String> {
    use crate::firmware::{backup, restore};
    let (anyway, any_port) = firmware_flags(flags, true)?;
    plat::no_agent_running(anyway)?;
    let set = backup::read(std::path::Path::new(dir))?;
    let imported = backup::provenance(&set.set)? == backup::Provenance::Imported;
    let _lock = board_lock()?;
    let (location, dev, token) = the_keyboard()?;
    if location != set.set.location && !imported && !any_port {
        return Err(format!(
            "the set was taken at USB location {}, and the keyboard is at {location}: --any-port if it is the same keyboard on another port",
            set.set.location
        ));
    }
    println!("restoring {dir} (build {}) onto build 0x{token:08x} at USB location {location}", set.set.source_token);
    // Each attempt after the first on a fresh handle, opened after 4 s and
    // checked to be the same keyboard.
    let report = restore::restore_set(dev, &set, dir, |_| {
        std::thread::sleep(std::time::Duration::from_secs(4));
        match the_keyboard() {
            Ok((l, d, t)) if (l.as_str(), t) == (location.as_str(), token) => restore::Reopen::Opened(d),
            Ok((l, _, t)) => restore::Reopen::Abort(format!("the keyboard changed during the restore: now build 0x{t:08x} at {l}")),
            Err(e) => restore::Reopen::Spent(e),
        }
    })?;
    for l in &report.lines {
        println!("{l}");
    }
    Ok(report.partial.map(|p| match p {
        restore::Partial::MacrosSkipped => Partial::MacrosSkipped,
        restore::Partial::Profiles(why) => Partial::Profiles(why),
    }))
}

/// A signed firmware feed, checked as the agent checks it (the pinned update
/// key, the feed's consistency and the bundled table): the release script's
/// gate before it uploads one.
pub fn firmware_check_feed(feed: &str, sig: &str, key: &[u8; 32]) -> Result<(), String> {
    let bytes = std::fs::read(feed).map_err(|e| format!("{feed}: {e}"))?;
    let sig = std::fs::read_to_string(sig).map_err(|e| format!("{sig}: {e}"))?;
    let r = crate::firmware::feed::open(&bytes, sig.trim(), key)?;
    println!("{}: its signature verifies and it is consistent; {} build(s), {} history row(s)", r.tag, r.builds.len(), r.history.len());
    for b in &r.builds {
        println!("  {} {} {} bytes sha256 {}", b.flavor, b.token, b.length, b.sha256);
    }
    Ok(())
}

/// The owner's Cancel for update `id` (AK820 Agent's button): published
/// through the same exclusive decision as the agent's own, so exactly one of
/// Cancel and the erase wins. Exit 0 when Cancel won, 1 when the erase had.
pub fn firmware_cancel(id: &str) -> Result<(), String> {
    use crate::firmware::txn::{self, Decision};
    if !txn::valid_id(id) {
        return Err(format!("not an update ID: {id}"));
    }
    let root = plat::state_dir().join("firmware");
    let dir = root.join(id);
    if !dir.is_dir() {
        // Not claimed yet: a request still waiting in the inbox is cancelled
        // by making its directory with the Cancel in it. The claim's
        // exclusive mkdir settles the race: if the agent's claim came first,
        // this is the ordinary Cancel below (F2's second verify, 7).
        // Answered already (busy, refused): that answer stands.
        if let Ok(said) = txn::read_regular(&root.join("requests").join(format!("{id}.refused"))) {
            return Err(format!("already answered: {}", said.trim()));
        }
        if !root.join("requests").join(format!("{id}.json")).is_file() {
            return Err(format!("no update {id}"));
        }
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                // Said by the one who made the directory: the owner's Cancel,
                // not an agent's claim that died before its journal.
                std::fs::write(dir.join(txn::OWNER_CANCEL), "ak820 firmware cancel\n").map_err(|e| format!("{}: {e}", dir.display()))?;
                txn::sync_dir(&dir)?;
                txn::sync_dir(&root)?;
                println!("cancelled before it started: nothing was opened");
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    match txn::decide(&dir, Decision::Cancel)? {
        Decision::Cancel => {
            // A busy answer the agent published meanwhile: the Cancel won
            // the request's claim, so its answer is the one that stands.
            let refused = root.join("requests").join(format!("{id}.refused"));
            if txn::read_journal(&dir).is_err() && refused.exists() {
                let tmp = root.join("requests").join(format!(".{id}.refused.cancel.tmp"));
                std::fs::write(&tmp, "cancelled before it started: nothing was opened\n")
                    .and_then(|_| std::fs::rename(&tmp, &refused))
                    .map_err(|e| format!("{}: {e}", refused.display()))?;
            }
            println!("cancelled: nothing will be erased");
            Ok(())
        }
        other => Err(format!("too late to cancel: the {} decision stands", other.word())),
    }
}

/// The updates on this machine, and how each stands.
pub fn firmware_status() -> Result<(), String> {
    use crate::firmware::txn;
    let root = plat::state_dir().join("firmware");
    let Ok(entries) = std::fs::read_dir(&root) else {
        println!("no firmware updates in {}", root.display());
        return Ok(());
    };
    let mut ids: Vec<String> =
        entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| txn::valid_id(n)).collect();
    ids.sort();
    for id in ids {
        let dir = root.join(&id);
        match txn::classify(&dir)? {
            txn::State::Blocked(why) => println!("{id}: BLOCKS new updates: {why}"),
            s => println!("{id}: {}", match &s {
                txn::State::Finished(p) => format!("{p:?}"),
                txn::State::Unjournaled { .. } => "claimed, never journaled".into(),
                txn::State::BeforeDecision(t) | txn::State::AuthorizedNotStarted(t) | txn::State::Open(t) | txn::State::StoppedUnrecorded(t) => {
                    format!("{:?} (unfinished)", t.journal.phase)
                }
                txn::State::Blocked(_) => unreachable!(),
            }),
        }
        if let Ok(j) = txn::read_journal(&dir) {
            for n in &j.notes {
                println!("    {n}");
            }
        }
    }
    Ok(())
}

/// The update key, or in a debug build with `--test-key` the tests' own.
fn update_key(test_key: bool) -> Result<[u8; 32], String> {
    if test_key {
        #[cfg(debug_assertions)]
        {
            println!("  (a debug build's test key: not the release's)");
            return Ok(crate::firmware::feed::test_key::public());
        }
        #[cfg(not(debug_assertions))]
        return Err("--test-key is a debug build's only".into());
    }
    Ok(crate::firmware::feed::UPDATE_KEY)
}

/// Common flags: `--flasher PATH`, `--anyway`, `--test-key`; the rest back.
struct FwFlags {
    flasher: std::path::PathBuf,
    anyway: bool,
    key: [u8; 32],
    /// The F2 gate's forced checksum failure on this update's first attempt
    /// (debug builds only).
    test_flip: bool,
    rest: Vec<String>,
}

fn fw_flags(flags: &[&str], takes_value: &[&str]) -> Result<FwFlags, String> {
    let (mut flasher, mut anyway, mut test_key, mut test_flip, mut rest) = (None, false, false, false, Vec::new());
    let mut it = flags.iter();
    while let Some(f) = it.next() {
        match *f {
            "--flasher" => flasher = Some(it.next().ok_or("--flasher needs a path")?.to_string()),
            "--anyway" => anyway = true,
            "--test-key" => test_key = true,
            "--test-flip" if cfg!(debug_assertions) => test_flip = true,
            "--test-flip" => return Err("--test-flip is for debug builds only".into()),
            other => {
                rest.push(other.to_string());
                if takes_value.contains(&other) {
                    rest.push(it.next().ok_or(format!("{other} needs a value"))?.to_string());
                }
            }
        }
    }
    let flasher = match flasher {
        Some(f) => std::path::PathBuf::from(f),
        None => std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(plat::FLASHER_EXE),
    };
    Ok(FwFlags { flasher, anyway, key: update_key(test_key)?, test_flip, rest })
}

/// Recovery under the held lock: what's unfinished is resumed from its
/// evidence (never reflashed), cleanup a crash cut short is done, and what
/// still stands is returned: (ID, why).
fn recover_cli(
    root: &std::path::Path,
    lock: &crate::firmware::txn::BoardLock,
    flasher: &std::path::Path,
    key: &[u8; 32],
) -> Result<Vec<(String, String)>, String> {
    use crate::firmware::{finish, txn};
    let say = |m: &str| println!("  {m}");
    let recovered = txn::recover(root, lock)?;
    let mut ended_badly = Vec::new();
    for mut t in recovered.open {
        println!("an update not finished: {} at {}", t.dir.display(), txn::phase_name(&t.journal.phase));
        // Another account sees it before its board I/O resumes.
        plat::mark_update(&t.dir)?;
        let hw = crate::firmware::hw::Hw {
            board: None,
            flasher: flasher.to_path_buf(),
            txn_dir: None,
            say: &say,
            source_tag: None,
            fn_esc: Default::default(),
            left: std::cell::Cell::new(true),
            test_flip: false,
            source_id: None,
        };
        let p = finish::finish(&mut t, &hw, key, None, true, &finish::Timing::default(), &mut |m| say(m))?;
        crate::firmware::agent::settle(&t.dir, flasher, &say);
        print_notes(&t.dir);
        println!("  -> {p:?}");
        // A restore that failed here ends the transaction (it's no blocker),
        // but it isn't done: reported with what stands.
        if let txn::Phase::Failed { at, why } = &p {
            ended_badly.push((t.journal.request.id.clone(), at.clone(), format!("failed at {at}: {why}")));
        } else if matches!(p, txn::Phase::Done) {
            if let Err(why) = partial_said(&t.dir) {
                ended_badly.push((t.journal.request.id.clone(), "restoring".into(), why));
            }
        }
    }
    crate::firmware::agent::settle_all(root, flasher, &say);
    let mut standing = txn::blockers(root)?;
    for (id, why) in &standing {
        // Retry advice only where the owner's retry would take it, by its own
        // checks (the others standing aside: each is advised on its own).
        match txn::read_journal(&root.join(id)) {
            Ok(j) => {
                let phase = txn::phase_name(&j.phase);
                match retry_takes(root, id, lock) {
                    Ok(_) => println!("standing: {id} at {phase} ({why}); `ak820 firmware retry {id}` once it can go on"),
                    Err(no) => println!("standing: {id} at {phase} ({why}); a retry won't take it: {no}"),
                }
            }
            Err(e) => println!("standing: {id}, its journal unreadable ({e}): {why}"),
        }
    }
    for (id, at, why) in &ended_badly {
        if at == "restoring" && retry_takes(root, id, lock).is_ok() {
            println!("ended unfinished: {id}, {why}; `ak820 firmware retry {id}` restores again");
        } else {
            println!("ended unfinished: {id}, {why}");
        }
    }
    standing.extend(ended_badly.into_iter().map(|(id, _, why)| (id, why)));
    Ok(standing)
}

/// The owner's retry as `firmware retry` judges it: recovery's checks, and
/// no other account's flash since (advice says only what a retry will do).
fn retry_takes(root: &std::path::Path, id: &str, lock: &crate::firmware::txn::BoardLock) -> Result<(), String> {
    let t = crate::firmware::txn::owner_retry(root, id, lock)?;
    match plat::flashed_elsewhere_since(t.journal.first_run_ns())? {
        Some(uid) => Err(format!("another account ({uid}) has flashed the keyboard since")),
        None => Ok(()),
    }
}

/// A done update's exit: done but for the macros (never agreed to), or a
/// journal that can't be read to say, is not plain success.
fn partial_said(dir: &std::path::Path) -> Result<(), String> {
    match crate::firmware::txn::read_journal(dir) {
        Ok(j) if j.macros_partial() => Err("updated, but the macros weren't restored: they're in the update's backup (see the notes)".into()),
        Ok(_) => Ok(()),
        Err(e) => Err(format!("done, but its journal couldn't be read to confirm the restore: {e}")),
    }
}

fn print_notes(dir: &std::path::Path) {
    if let Ok(j) = crate::firmware::txn::read_journal(dir) {
        for n in &j.notes {
            println!("  note: {n}");
        }
    }
}

/// The exclusive guard for an update's commands, and the checks before it:
/// no agent running (or `--anyway`), no other account's unfinished update.
fn update_guard(anyway: bool) -> Result<crate::firmware::txn::BoardLock, String> {
    plat::no_agent_running(anyway)?;
    let guard = plat::take_board_waiting(std::time::Duration::from_secs(3))?
        .ok_or("the keyboard stayed busy for 3 s (an update, a backup or a restore, or another ak820 command using it)")?;
    // Under the lock, before any recovery I/O.
    if let Some(why) = plat::other_account_updating()? {
        return Err(why);
    }
    Ok(crate::firmware::txn::BoardLock::held(guard))
}

/// Recovery alone, as the agent runs it at its start.
pub fn firmware_resume(flags: &[&str]) -> Result<(), String> {
    let f = fw_flags(flags, &[])?;
    if let Some(x) = f.rest.first() {
        return Err(format!("firmware resume: unknown flag {x}"));
    }
    let lock = update_guard(f.anyway)?;
    // Its run in the log whenever it ends (the busy rule).
    let _ran = crate::firmware::agent::RanGuard(format!("cli-{}", std::process::id()));
    let standing = recover_cli(&plat::state_dir().join("firmware"), &lock, &f.flasher, &f.key)?;
    if standing.is_empty() {
        println!("nothing stands");
        Ok(())
    } else {
        Err(format!("{} update(s) still stand", standing.len()))
    }
}

/// The owner's retry of a held update (or Restore Again after a failed
/// restore): finished again from its evidence, never reflashed.
pub fn firmware_retry(flags: &[&str]) -> Result<(), String> {
    use crate::firmware::{finish, txn};
    let f = fw_flags(flags, &[])?;
    let [id] = f.rest.as_slice() else { return Err("firmware retry ID".into()) };
    if !txn::valid_id(id) {
        return Err(format!("not an update ID: {id}"));
    }
    let lock = update_guard(f.anyway)?;
    // Its run in the log whenever it ends (the busy rule).
    let _ran = crate::firmware::agent::RanGuard(format!("cli-{}", std::process::id()));
    let root = plat::state_dir().join("firmware");
    let was_done = |r: &std::path::Path| txn::read_journal(&r.join(id)).is_ok_and(|j| matches!(j.phase, txn::Phase::Done));
    let done_before = was_done(&root);
    recover_cli(&root, &lock, &f.flasher, &f.key)?;
    // An interrupted run of this very update, finished by the recovery just
    // above: that is the retry's result, not an error (found on white 12-09,
    // a restore killed mid-way, then retried).
    if !done_before && was_done(&root) {
        println!("{id}: Done (finished by the recovery above; nothing left to retry)");
        drop(lock);
        return partial_said(&root.join(id));
    }
    // Checked under the lock as recovery judges it, marked for every
    // account, and only then reopened (F2's second verify, 6).
    let mut t = txn::owner_retry(&root, id, &lock)?;
    if let Some(uid) = plat::flashed_elsewhere_since(t.journal.first_run_ns())? {
        return Err(format!(
            "another account ({uid}) has flashed the keyboard since: this update's backup is older than what's on it now, and isn't restored over it (it stays on disk)"
        ));
    }
    let dir = t.dir.clone();
    plat::mark_update(&dir)?;
    t.retry_by_owner()?;
    let say = |m: &str| println!("  {m}");
    let hw = crate::firmware::hw::Hw {
        board: None,
        flasher: f.flasher.clone(),
        txn_dir: None,
        say: &say,
        source_tag: None,
        fn_esc: Default::default(),
        left: std::cell::Cell::new(true),
        test_flip: false,
        source_id: None,
    };
    let p = finish::finish(&mut t, &hw, &f.key, None, true, &finish::Timing::default(), &mut |m| say(m))?;
    crate::firmware::agent::settle(&dir, &f.flasher, &say);
    print_notes(&dir);
    println!("{id}: {p:?}");
    drop(lock);
    if matches!(p, txn::Phase::Done) {
        partial_said(&dir)
    } else {
        Err(format!("the update stands at {p:?}"))
    }
}

/// The update end to end, from the terminal: the same core the agent runs.
pub fn firmware_update(flags: &[&str]) -> Result<(), String> {
    use crate::firmware::{finish, pipeline, txn};
    // This command's arrival, first of all: anything it does before the
    // lock (the feed, the flasher's version) can span another update's end
    // (F2's eleventh and twelfth verifies, 1).
    let arrived = txn::wall_ns();
    let f = fw_flags(flags, &["--feed", "--sig", "--image", "--flavor"])?;
    let (mut feed, mut sig, mut image, mut flavor, mut confirm) = (None, None, None, "daily".to_string(), false);
    let mut drop_macros = false;
    let mut it = f.rest.iter();
    while let Some(x) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| format!("{x} needs a value"));
        match x.as_str() {
            "--feed" => feed = Some(val()?),
            "--sig" => sig = Some(val()?),
            "--image" => image = Some(val()?),
            "--flavor" => flavor = val()?,
            "--confirm-unknown" => confirm = true,
            "--drop-macros" => drop_macros = true,
            other => return Err(format!("firmware update: unknown flag {other}")),
        }
    }
    let (Some(feed), Some(sig), Some(image)) = (feed, sig, image) else {
        return Err("firmware update needs --feed, --sig and --image".into());
    };
    let feed_bytes = std::fs::read(&feed).map_err(|e| format!("{feed}: {e}"))?;
    let sig_text = std::fs::read_to_string(&sig).map_err(|e| format!("{sig}: {e}"))?;
    let tag = serde_json::from_slice::<serde_json::Value>(&feed_bytes)
        .ok()
        .and_then(|v| v.get("tag")?.as_str().map(String::from))
        .ok_or("the feed names no tag")?;
    if !f.flasher.is_file() {
        return Err(format!("no flasher at {} (--flasher PATH)", f.flasher.display()));
    }
    plat::flasher_runs(&f.flasher)?;

    // An update that ran since this command's arrival, even one ended by
    // the time the lock is had, makes it busy, as the agent's inbox does.
    // One exclusive guard from recovery to the restore's end, taken before
    // the board's handle is opened and declared before it, so it outlives it.
    let lock = update_guard(f.anyway)?;
    let root = plat::state_dir().join("firmware");
    let say = |m: &str| println!("  {m}");
    let standing = recover_cli(&root, &lock, &f.flasher, &f.key)?;
    if !standing.is_empty() {
        return Err("earlier updates stand: settle them first".into());
    }
    // This command's own run, in the log whenever it ends: a second command
    // waiting on the lock sees it, journaled or not (F2's seventeenth
    // verify, 1).
    let _ran = crate::firmware::agent::RanGuard(format!("cli-update-{}", std::process::id()));
    if let Some(other) = txn::arrived_during(&root, "", arrived)?.or(txn::ran_since(&root, "", arrived)?) {
        return Err(format!("busy: update {other} ran while this one waited; nothing was opened (run it again if you still want it)"));
    }

    let (location, dev, token) = the_keyboard()?;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?;
    let now = since.as_secs();
    let id = format!("cli-{now}-{:09}", since.subsec_nanos());
    let image = std::fs::canonicalize(&image).map_err(|e| format!("{image}: {e}"))?;
    let req = txn::Request {
        id: id.clone(),
        source_token: format!("0x{token:08x}"),
        location: location.clone(),
        source_id: None,
        tag: tag.clone(),
        flavor,
        unknown_confirmed: confirm,
        macros_dropped_ok: drop_macros,
        // Ten minutes from the command's arrival, not from here: a sleep in
        // its preparation uses them up (F2's fifteenth verify, 2).
        expires: arrived / 1_000_000_000 + 600,
        image,
    };
    let stamp = local_stamp();
    let inp = pipeline::Inputs {
        root: &root,
        lock: &root.join("unused.lock"),
        feed: &feed_bytes,
        feed_sig: sig_text.trim(),
        now_unix: &txn::unix_now,
        arrived_ns: Some(arrived),
        saved: &stamp,
    };
    let hw = crate::firmware::hw::Hw {
        board: Some(&dev),
        flasher: f.flasher.clone(),
        txn_dir: Some(root.join(&id)),
        say: &say,
        source_tag: crate::firmware::feed::tag_of(token, &feed_bytes, sig_text.trim(), &f.key),
        fn_esc: Default::default(),
        left: std::cell::Cell::new(false),
        test_flip: f.test_flip,
        source_id: None,
    };
    println!("updating build 0x{token:08x} at USB location {location} to {tag} ({id})");
    let dir = root.join(&id);
    plat::mark_update(&dir)?;
    let outcome = pipeline::run_locked_keyed_pub(&dev, &hw, req, &inp, &lock, &f.key);
    let result = match outcome {
        Ok(pipeline::Outcome::HandedOff { attempt, authorized }) => {
            println!("  flashing ({})", attempt.display());
            let mut t = txn::Txn { dir: dir.clone(), journal: txn::read_journal(&dir)? };
            finish::finish(&mut t, &hw, &f.key, Some(&authorized), false, &finish::Timing::default(), &mut |m| say(m))
        }
        Ok(other) => Err(format!("not flashed: {other:?}")),
        Err(e) => Err(e),
    };
    if let Some(cancelled) = crate::firmware::agent::settle_own(&root, &dir, &lock, &f.flasher, &say) {
        return Err(cancelled);
    }
    print_notes(&dir);
    drop(dev);
    drop(lock);
    let p = result?;
    println!("{id}: {p:?}");
    println!("(the agent syncs the keyboard's clock when it next sees it)");
    if matches!(p, txn::Phase::Done) {
        partial_said(&dir)
    } else {
        Err(format!("the update ended {p:?}"))
    }
}

pub fn firmware_import(dir: &str, keymap: &str, lighting: &str, profiles: Option<&str>) -> Result<(), String> {
    use std::path::Path;
    let set = crate::firmware::backup::import(Path::new(dir), &local_stamp(), Path::new(keymap), Path::new(lighting), profiles.map(Path::new))?;
    println!("imported the Python tools' backups as {dir}: {} layers; lighting {}; profiles {}", set.keymap.layers, set.lighting, set.set.profiles);
    Ok(())
}

pub fn firmware_show(dir: &str) -> Result<(), String> {
    let set = crate::firmware::backup::read(std::path::Path::new(dir))?;
    println!("saved      : {}", set.set.saved);
    println!("build      : {} at USB location {}", set.set.source_token, set.set.location);
    println!("keymap     : {} layers, {} bytes, protocol 0x{:04X}", set.keymap.layers, set.keymap.keymap.len(), set.keymap.protocol);
    for (l, row) in set.keymap.encoders.iter().enumerate() {
        for (i, [ccw, cw]) in row.iter().enumerate() {
            println!("  layer {l} knob {i}: ccw 0x{ccw:04X}, cw 0x{cw:04X}");
        }
    }
    let used = set.keymap.macros.as_deref().map(|m| crate::firmware::keymap::macros_used(m).len()).unwrap_or(0);
    println!("macros     : {used} bytes used");
    println!("lighting   : {}", set.lighting);
    match &set.profiles {
        Some(p) => println!(
            "profiles   : format {}, {} saved, the switch on {}",
            p.format,
            crate::firmware::profiles::held(&p.block),
            p.switch.map(|s| s.name()).unwrap_or("an unknown side")
        ),
        None => println!("profiles   : {}", set.set.profiles),
    }
    Ok(())
}
