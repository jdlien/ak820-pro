//! The keyboard's firmware, updated from the app (F4 of
//! `plans/FIRMWARE-UPDATE-PLAN.md`): the Mac's `FirmwareUpdater`
//! (`Firmware.swift`), ported. The app finds the latest release's signed
//! feed, downloads and checks the image, and hands the agent a request; the
//! agent verifies the feed's signature itself, backs up, flashes and
//! restores. The app only shows where it stands, and offers Cancel until the
//! erase is decided.
//!
//! Where the Mac's differs, on purpose:
//! - the feed's signature and consistency are checked here too, with the
//!   agent's own key, so nothing is offered that the agent would refuse;
//! - the build the agent would select is selected first (`feed::select`),
//!   so a refusal it would make (no downgrades, changed screen assets) is
//!   said before anything is downloaded;
//! - Try Again and Restore Again are judged from the journal (held, or
//!   failed in its restore), as `recoverable` judges them;
//! - a Cancel that didn't take is said under the status line until the
//!   update ends (the Mac's lands in `progress`, which the steps page shows
//!   only for a phase it has no words for).

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use ak820_agent::firmware::{feed, txn};

use crate::firmware::{self, state_dir};
use crate::log;
use crate::model::AgentStatus;

/// The latest release's feed (GitHub's redirect to the newest release's
/// asset), and where its builds are.
pub const FEED_URL: &str = "https://github.com/jdlien/ak820-pro/releases/latest/download/firmware-release.json";
pub const RELEASES_URL: &str = "https://github.com/jdlien/ak820-pro/releases/download";

/// How often the feed is read again on its own.
const RECHECK: Duration = Duration::from_secs(6 * 3600);

pub const CANCELLED_TEXT: &str = "Cancelled. Nothing on the keyboard was changed.";

/// The steps the window lists, and the agent's phases in each.
pub const STEPS: [(&str, &[&str]); 6] = [
    ("Checking the firmware", &["", "claimed", "verified"]),
    ("Backing up your settings", &["backed-up"]),
    ("Entering update mode", &["awaiting-bootloader", "authorized"]),
    ("Installing the firmware", &["flashing", "flashed"]),
    ("Restoring your settings", &["restoring"]),
    ("Done", &["done"]),
];

/// The feed as read: its parsed release, its exact text and signature (the
/// request carries both, for the agent's own check).
#[derive(Clone, Debug)]
pub struct FeedCopy {
    pub release: feed::Release,
    pub text: String,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Idle,
    Downloading,
    /// Handed to the agent: its ID.
    Waiting(String),
    /// Its ID, and whether it ended updated with everything restored.
    Finished(String, bool),
    /// Before the agent had it: why.
    Failed(String),
}

/// What can be offered for this keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub tag: String,
    /// A build no release names (a dev build): the owner picks the panel,
    /// and the button names the replacement.
    pub unknown: bool,
}

pub struct Updater {
    pub feed: Option<FeedCopy>,
    /// Why the last read of the feed failed.
    pub feed_error: Option<String>,
    last_check: Option<SystemTime>,
    pub checking: bool,
    pub step: Step,
    pub phase: String,
    pub progress: String,
    /// The release being installed, for the window's own lines.
    pub tag: String,
    pub notes: Vec<String>,
    pub cancelling: bool,
    /// A Cancel that didn't take, said until the update ends.
    pub cancel_note: Option<String>,
    /// The offer (keyboard build, target, flavour) whose last update stopped
    /// because the macros won't fit: the window offers to go on without them
    /// for that offer only.
    pub macros_wont_fit_for: Option<String>,
    started_for: Option<String>,
    /// The furthest step reached: a failure or a hold is shown at it.
    pub reached: usize,
    /// A Try Again sent: the journal as it stood (phase, notes), and when.
    /// Followed until the journal moves, the agent refuses it, or a minute
    /// passes, since the agent takes the request before it reopens the
    /// journal.
    retry_sent: Option<(String, usize, SystemTime)>,
    /// The journal as the window last showed it (its phase and notes'
    /// count): what Try Again confirms, never what's on disk at the click.
    seen_journal: Option<(String, usize)>,
    /// Polled by the window's timer.
    pub following: bool,
}

static UPDATER: LazyLock<Mutex<Updater>> = LazyLock::new(|| Mutex::new(Updater::new()));

impl Default for Updater {
    fn default() -> Self {
        Updater::new()
    }
}

pub fn lock() -> MutexGuard<'static, Updater> {
    UPDATER.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn offer_key(token: &str, tag: &str, flavor: &str) -> String {
    format!("{}|{tag}|{flavor}", token.to_ascii_lowercase())
}

/// Health page 6's token, `0x%08x`, as a number.
pub fn parse_token(token: &str) -> Option<u32> {
    let t = token.trim();
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"))?;
    u32::from_str_radix(hex, 16).ok()
}

/// What the running build is, as the feed names it: its tag and flavour.
pub fn running(release: &feed::Release, token: &str) -> Option<(String, String)> {
    match feed::identify(release, parse_token(token)?) {
        feed::Source::Released(r) => Some((r.tag, r.flavor)),
        feed::Source::Unknown => None,
    }
}

/// What can be offered: a newer release in the running build's flavour, or,
/// for a build no release names, the latest (the owner picks the panel and
/// confirms).
pub fn offer_for(release: &feed::Release, token: &str) -> Option<Offer> {
    match feed::identify(release, parse_token(token)?) {
        feed::Source::Released(r) => {
            let newer = feed::version(&r.tag)? < feed::version(&release.tag)?;
            (newer && release.builds.iter().any(|b| b.flavor == r.flavor)).then(|| Offer { tag: release.tag.clone(), unknown: false })
        }
        feed::Source::Unknown => Some(Offer { tag: release.tag.clone(), unknown: true }),
    }
}

/// The offer for this keyboard now; none while updates are switched off
/// (an update under way, queued or to finish is still shown).
pub fn offer(token: Option<&str>) -> Option<Offer> {
    if !firmware::updates_enabled() {
        return None;
    }
    offer_for(&lock().feed.as_ref()?.release, token?)
}

// ---- The feed and the image ------------------------------------------------

/// A development build's test source: `AK820_FIRMWARE_FEED`, a folder with
/// `firmware-release.json`, its `.sig` and the images by file name. Its
/// signature is still checked with the release key, as the agent checks it.
fn test_folder() -> Option<PathBuf> {
    if option_env!("AK820_UPDATE_TEST_KEY").is_some() || cfg!(debug_assertions) {
        return std::env::var_os("AK820_FIRMWARE_FEED").map(PathBuf::from);
    }
    None
}

/// An HTTPS GET, redirects followed (GitHub's downloads are redirects) but
/// never to plain HTTP; the body whole, at most `limit` bytes. What it
/// fetches is authenticated by the feed's signature, never by the transport.
fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let tls = native_tls::TlsConnector::new().map_err(|e| format!("TLS: {e}"))?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(tls))
        .https_only(true)
        .redirects(5)
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build();
    let name = url.rsplit('/').next().unwrap_or(url);
    let r = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("{name}: HTTP {code}"),
        other => format!("{name}: {other}"),
    })?;
    let mut out = Vec::new();
    r.into_reader().take(limit + 1).read_to_end(&mut out).map_err(|e| format!("{name}: {e}"))?;
    if out.len() as u64 > limit {
        return Err(format!("{name}: larger than {limit} bytes"));
    }
    Ok(out)
}

/// A file name the feed gives, plain: no folder, nothing hidden.
fn plain_name(name: &str) -> Result<&str, String> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':', '?', '#', '%']) {
        return Err(format!("the release names a file {name:?} that isn't a plain name"));
    }
    Ok(name)
}

/// The feed and its signature, read and checked as the agent checks them.
fn fetch_feed() -> Result<FeedCopy, String> {
    let (bytes, sig) = match test_folder() {
        Some(dir) => (
            std::fs::read(dir.join("firmware-release.json")).map_err(|e| format!("firmware-release.json: {e}"))?,
            std::fs::read(dir.join("firmware-release.json.sig")).map_err(|e| format!("firmware-release.json.sig: {e}"))?,
        ),
        None => (get(FEED_URL, 1 << 20)?, get(&format!("{FEED_URL}.sig"), 4096)?),
    };
    let sig = String::from_utf8(sig).map_err(|_| "the feed's signature isn't text".to_string())?.trim().to_string();
    let release = feed::open(&bytes, &sig, &feed::UPDATE_KEY)?;
    feed::validate(&release, feed::BUNDLED)?;
    let text = String::from_utf8(bytes).map_err(|_| "the feed isn't text".to_string())?;
    Ok(FeedCopy { release, text, sig })
}

/// The latest release's feed, at most every 6 hours (or now when forced),
/// on a thread of its own; the window is poked when it's in.
pub fn check_feed(force: bool) {
    {
        let mut u = lock();
        if u.checking {
            return;
        }
        if !force && u.last_check.and_then(|t| t.elapsed().ok()).is_some_and(|age| age < RECHECK) {
            return;
        }
        u.last_check = Some(SystemTime::now());
        u.checking = true;
    }
    let spawned = std::thread::Builder::new().name("firmware-feed".into()).spawn(|| {
        let r = fetch_feed();
        let mut u = lock();
        u.checking = false;
        match r {
            Ok(f) => {
                u.feed = Some(f);
                u.feed_error = None;
            }
            Err(e) => {
                log::line(&format!("the firmware feed: {e}"));
                u.feed_error = Some(e);
            }
        }
        drop(u);
        crate::app::poke();
    });
    if spawned.is_err() {
        lock().checking = false;
    }
}

/// A debug build's design preview: the model set to a page's state, the
/// feed given, nothing fetched or followed.
#[cfg(debug_assertions)]
pub fn preview(feed: Option<FeedCopy>, step: Step, phase: &str, reached: usize, notes: Vec<String>) {
    PREVIEW.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut u = lock();
    u.feed = feed;
    u.last_check = Some(SystemTime::now());
    u.tag = u.feed.as_ref().map(|f| f.release.tag.clone()).unwrap_or_default();
    u.step = step;
    u.phase = phase.into();
    u.reached = reached;
    u.notes = notes;
    u.following = false;
}

/// The feed as the debug preview reads it: a folder's (`AK820_FIRMWARE_FEED`),
/// checked as ever.
#[cfg(debug_assertions)]
pub fn preview_feed() -> Option<FeedCopy> {
    fetch_feed().inspect_err(|e| log::line(&format!("preview feed: {e}"))).ok()
}

/// The image of a release's build, whole.
fn fetch_image(tag: &str, file: &str) -> Result<Vec<u8>, String> {
    let file = plain_name(file)?;
    match test_folder() {
        Some(dir) => std::fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}")),
        None => get(&format!("{RELEASES_URL}/{tag}/{file}"), feed::MAX_IMAGE as u64),
    }
}

/// Written whole and synced, then renamed into place.
fn write_then_rename(tmp: &std::path::Path, dest: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let r = (|| {
        let mut f = std::fs::File::create(tmp)?;
        std::io::Write::write_all(&mut f, bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(tmp, dest)
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    r.map_err(|e| format!("{}: {e}", dest.display()))
}

/// A request ID: `app-<unix seconds>-<random>`.
fn new_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(txn::wall_ns() as u128);
    h.write_u32(std::process::id());
    format!("app-{}-{}", txn::unix_now(), h.finish() as u32)
}

// ---- The update ----------------------------------------------------------

/// A debug build's preview: the window's buttons do nothing real (codex,
/// F4's first round, 9).
static PREVIEW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn previewing() -> bool {
    PREVIEW.load(std::sync::atomic::Ordering::Relaxed)
}

/// What the owner confirmed, as the window showed it: the keyboard's build,
/// the release as it was on screen (its feed, whole), the flavour, and the
/// two consents. Never the feed as it is now: a refresh between the page and
/// the click can't change what's installed (codex, F4's first round, 9).
#[derive(Clone, Debug)]
pub struct Chosen {
    pub token: String,
    pub feed: FeedCopy,
    /// The keyboard the page showed: its USB location and arrival.
    pub keyboard: Option<(String, u64)>,
    pub flavor: String,
    pub unknown_confirmed: bool,
    pub macros_dropped_ok: bool,
    /// When the owner clicked (Unix seconds): the request's ten minutes run
    /// from here.
    pub clicked: u64,
}

/// The last request this app published, kept until its result is seen
/// (the window closed on its end), so a relaunch shows how it ended
/// (codex, F4's first round, 10). Beside the staged images.
fn last_request_path() -> Option<PathBuf> {
    state_dir().parent().map(|p| p.join("firmware-staged").join("last-request"))
}

fn last_request() -> Option<String> {
    let text = txn::read_regular(&last_request_path()?).ok()?;
    let id = text.trim();
    (id.starts_with("app-") && txn::valid_id(id)).then(|| id.to_string())
}

/// Something of the request is still there to say how it went: itself, its
/// answer, or its transaction. One with none of them is forgotten.
/// A look only: the observer's (every two seconds) may fall between the
/// pointer's write and the request's publication, so it never forgets
/// anything; the window's reattach does (codex, F4's third round).
fn known(id: &str) -> bool {
    let inbox = firmware::inbox();
    !firmware::definitely_absent(&inbox.join(format!("{id}.json")))
        || !firmware::definitely_absent(&inbox.join(format!("{id}.refused")))
        || !firmware::definitely_absent(&firmware::state_dir().join(id))
}

/// An update's result the owner hasn't seen: ended in this app's model, or
/// the last request's, still there to read after a relaunch. The Firmware
/// row offers it ("Result…"), so it's never out of reach once the offer
/// itself is gone (codex, F4's second round, 6).
pub fn unseen_result() -> bool {
    if matches!(lock().step, Step::Finished(..)) {
        return true;
    }
    last_request().is_some_and(|id| known(&id))
}

fn forget_last_request(id: &str) {
    if last_request().as_deref() == Some(id) {
        if let Some(p) = last_request_path() {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Download and check the image, then hand the agent its request.
pub fn start(chosen: &Chosen) {
    let mut u = lock();
    if matches!(u.step, Step::Downloading | Step::Waiting(_)) {
        return;
    }
    if previewing() {
        u.step = Step::Failed("A preview: nothing is sent.".into());
        return;
    }
    let (token, flavor) = (chosen.token.as_str(), chosen.flavor.as_str());
    let (unknown_confirmed, macros_dropped_ok) = (chosen.unknown_confirmed, chosen.macros_dropped_ok);
    let f = chosen.feed.clone();
    let Some(build) = f.release.builds.iter().find(|b| b.flavor == flavor).cloned() else {
        u.step = Step::Failed(format!("{} has no {flavor} build.", f.release.tag));
        return;
    };
    let Some(tok) = parse_token(token) else {
        u.step = Step::Failed("The keyboard's build couldn't be read. Connect it by USB and try again.".into());
        return;
    };
    // The agent's own selection, made first: what it would refuse isn't
    // downloaded.
    if let Err(why) = feed::select(&f.release, &feed::identify(&f.release, tok), flavor, unknown_confirmed) {
        u.step = Step::Failed(format!("This update can't be installed from the app: {why}."));
        return;
    }
    // The keyboard the page showed, still alone there: its port and its
    // arrival, both carried in the request for the agent's own check before
    // its claim (codex, F4's second round).
    let Some((location, arrival)) = chosen.keyboard.clone() else {
        u.step = Step::Failed("Connect exactly one AK820 Pro by USB, then try again.".into());
        return;
    };
    if firmware::the_keyboard() != Some((location.clone(), arrival)) {
        u.step = Step::Failed("The keyboard on USB changed since this page was shown. Look again, then update.".into());
        return;
    }
    let expires = chosen.clicked + 600;
    let tag = f.release.tag.clone();
    u.started_for = Some(offer_key(token, &tag, flavor));
    u.tag = tag.clone();
    u.step = Step::Downloading;
    u.notes.clear();
    u.phase.clear();
    u.cancel_note = None;
    u.reached = 0;
    u.seen_journal = None;
    u.progress = format!("Downloading {tag}…");
    drop(u);
    let (token, flavor) = (token.to_string(), flavor.to_string());
    let work = move || {
        let r = (|| -> Result<String, String> {
            let data = fetch_image(&tag, &build.file)?;
            if feed::check_image(&data, &build).is_err() {
                return Err("The downloaded firmware doesn't match the release. Nothing was changed.".into());
            }
            // Outside the agent's transactions (firmware\<id>\): a folder
            // there would read as one.
            let staged = state_dir().parent().map(|p| p.join("firmware-staged")).ok_or("no staging folder")?;
            std::fs::create_dir_all(&staged).map_err(|e| format!("{}: {e}", staged.display()))?;
            let image = staged.join(format!("{tag}-{flavor}.bin"));
            write_then_rename(&staged.join(format!(".{tag}-{flavor}.bin.tmp")), &image, &data)?;
            let id = new_id();
            // Ten minutes from the click, not from the download's end.
            let request = serde_json::json!({
                "id": id, "source_token": token, "location": location, "source_id": arrival,
                "tag": tag, "flavor": flavor,
                "unknown_confirmed": unknown_confirmed, "macros_dropped_ok": macros_dropped_ok,
                "expires": expires,
                "image": image, "feed": f.text, "feed_sig": f.sig,
            });
            let inbox = firmware::inbox();
            std::fs::create_dir_all(&inbox).map_err(|e| format!("{}: {e}", inbox.display()))?;
            // Published by the rename. On Windows the agent takes the file's
            // modification time as its arrival (a rename doesn't move it):
            // written the moment before.
            let body = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
            // Kept before it's published: a relaunch finds its result.
            if let Some(p) = last_request_path() {
                write_then_rename(&staged.join(".last-request.tmp"), &p, id.as_bytes())?;
            }
            write_then_rename(&inbox.join(format!(".{id}.json.tmp")), &inbox.join(format!("{id}.json")), &body)?;
            log::line(&format!("firmware: asked the agent for {tag} ({flavor}) as {id}"));
            Ok(id)
        })();
        let mut u = lock();
        match r {
            Ok(id) => {
                u.progress = "Starting…".into();
                u.step = Step::Waiting(id);
                u.following = true;
            }
            Err(e) => {
                log::line(&format!("firmware: {e}"));
                u.step = Step::Failed(e);
            }
        }
        drop(u);
        crate::app::poke();
    };
    if std::thread::Builder::new().name("firmware-download".into()).spawn(work).is_err() {
        lock().step = Step::Failed("The download couldn't start.".into());
    }
}

impl Updater {
    pub fn new() -> Updater {
        Updater {
            feed: None,
            feed_error: None,
            last_check: None,
            checking: false,
            step: Step::Idle,
            phase: String::new(),
            progress: String::new(),
            tag: String::new(),
            notes: Vec::new(),
            cancelling: false,
            cancel_note: None,
            macros_wont_fit_for: None,
            started_for: None,
            reached: 0,
            retry_sent: None,
            seen_journal: None,
            following: false,
        }
    }

    /// Follow the agent: its status file while it runs, then the journal.
    pub fn poll(&mut self) {
        let id = match &self.step {
            Step::Waiting(id) => id.clone(),
            _ => return,
        };
        let status = AgentStatus::read();
        if status.get("firmware_id") == Some(id.as_str()) {
            if let Some(p) = status.get("firmware_phase") {
                self.phase = p.to_string();
            }
            if let Some(p) = status.get("firmware_progress") {
                self.progress = p.to_string();
            }
        }
        let mut journal_read = false;
        let mut macros_skipped = false;
        if let Ok(j) = txn::read_journal(&state_dir().join(&id)) {
            journal_read = true;
            self.seen_journal = Some((txn::phase_name(&j.phase).to_string(), j.notes.len()));
            macros_skipped = j.macros_partial();
            self.notes = j.notes.clone();
            // The offer it ran, from its own record: kept after a relaunch,
            // so a stop on the macros still offers to go on without them.
            if self.started_for.is_none() {
                self.started_for = Some(offer_key(&j.request.source_token, &j.request.tag, &j.request.flavor));
            }
            self.tag = j.request.tag.clone();
            match &j.phase {
                txn::Phase::Failed { why, .. } => {
                    self.phase = "failed".into();
                    self.progress = format!("The update stopped: {why}");
                }
                txn::Phase::Held { why } => {
                    self.phase = "held".into();
                    self.progress = why.clone();
                }
                p => self.phase = txn::phase_name(p).into(),
            }
        }
        if let Some(i) = STEPS.iter().position(|(_, phases)| phases.contains(&self.phase.as_str())) {
            self.reached = self.reached.max(i);
        }
        // Answered without a transaction (refused, busy, or cancelled before
        // its claim): the answer beside the request, removed only once the
        // request is gone (definitely), so the agent never runs an answered
        // one.
        let inbox = firmware::inbox();
        let request_gone = firmware::definitely_absent(&inbox.join(format!("{id}.json")));
        let refused = inbox.join(format!("{id}.refused"));
        let mut answered = false;
        if let Ok(why) = txn::read_regular(&refused) {
            answered = true;
            let mut text = why.trim().to_string();
            // The durable decision wins: a Cancel that took the request's
            // claim is the answer, whatever was published beside it.
            if firmware::cancelled_before_claim(&id) {
                text = "cancelled before it started: nothing was opened".into();
            }
            let cancelled = text.starts_with("cancelled");
            self.phase = if cancelled { "cancelled" } else { "refused" }.into();
            self.progress = if cancelled { CANCELLED_TEXT.into() } else { format!("The update didn't start: {text}") };
        }
        let active = status.get("firmware_id") == Some(id.as_str()) && status.get("firmware_active") == Some("true");
        let retry_file = inbox.join(format!("{id}.retry"));
        if let Some((p, n, at)) = &self.retry_sent {
            if self.phase != "refused" && self.phase == *p && self.notes.len() == *n {
                if at.elapsed().unwrap_or_default() < Duration::from_secs(60) {
                    return;
                }
                if retry_file.exists() {
                    self.progress = "Waiting for AK820 Agent. Is it switched on?".into();
                    return;
                }
            }
        }
        self.retry_sent = None;
        let ended = ["done", "failed", "held", "cancelled", "refused"].contains(&self.phase.as_str());
        // The request (or the owner's retry) stays until the agent answers it.
        let pending = !request_gone || retry_file.exists();
        // Done is said only from the journal itself, read on this look: a
        // partial result (the macros) is in it, not in the heartbeat. Never
        // while its own Cancel is still running: its answer may be the one
        // that stands.
        let done_unread = self.phase == "done" && !journal_read;
        if ended && !active && !pending && !self.cancelling && !done_unread {
            if self.phase == "refused" && firmware::cancelled_before_claim(&id) {
                self.phase = "cancelled".into();
                self.progress = CANCELLED_TEXT.into();
            }
            if self.phase == "failed" && self.progress.contains("the macros use") {
                self.macros_wont_fit_for = self.started_for.clone();
            }
            if self.phase == "done" {
                self.macros_wont_fit_for = None;
            }
            self.following = false;
            // The answer beside the request stays until the owner has seen
            // it (reset, when the window closes on it): the observer may end
            // the update here with no window open (codex, F4's second round,
            // 6).
            let _ = answered;
            if self.phase == "done" && macros_skipped {
                self.progress = format!("Updated to {}, but your macros couldn't be restored. They're in the backup.", self.tag);
            }
            log::line(&format!("firmware: {id} ended {}", self.phase));
            self.step = Step::Finished(id, self.phase == "done" && !macros_skipped);
        }
    }

    /// Cancel is offered until the erase is decided ("answering": refused,
    /// its answer not yet saved; a Cancel still stands until it is).
    pub fn can_cancel(&self) -> bool {
        matches!(self.step, Step::Waiting(_))
            && ["", "claimed", "answering", "verified", "backed-up", "awaiting-bootloader"].contains(&self.phase.as_str())
    }

    /// The ended update can be finished: held (Try Again) or failed in its
    /// restore (Restore Again), by its journal, and never over a later flash.
    pub fn can_retry(&self) -> bool {
        let Step::Finished(id, false) = &self.step else { return false };
        let Some(journals) = firmware::all_journals() else { return false };
        let Some((_, j)) = journals.iter().find(|(i, _)| i == id) else { return false };
        firmware::finishable(&j.phase) && !firmware::superseded(id, j, &journals)
    }

    /// The button's word for it.
    pub fn retry_label(&self) -> &'static str {
        if self.phase == "held" {
            "Try Again"
        } else {
            "Restore Again"
        }
    }

    /// Back to the start (the window closed on an update that ended or never
    /// began).
    pub fn reset(&mut self) {
        // An ended update's result seen (the window closed on it): a
        // relaunch no longer brings it back, and its answer beside the
        // request goes, once the request itself is gone (never before: the
        // agent must never run an answered one). Never in a preview.
        if let Step::Finished(id, _) = &self.step {
            if !previewing() {
                let inbox = firmware::inbox();
                if firmware::definitely_absent(&inbox.join(format!("{id}.json"))) {
                    let _ = std::fs::remove_file(inbox.join(format!("{id}.refused")));
                }
                forget_last_request(id);
            }
        }
        self.seen_journal = None;
        self.following = false;
        self.tag.clear();
        self.started_for = None;
        self.reached = 0;
        self.step = Step::Idle;
        self.phase.clear();
        self.progress.clear();
        self.notes.clear();
        self.cancel_note = None;
    }

    /// The one line under the steps: the window's own words for each phase,
    /// the agent's only where it explains a stop.
    pub fn status_line(&self) -> String {
        let tag = if self.tag.is_empty() { "the firmware" } else { self.tag.as_str() };
        match &self.step {
            Step::Downloading => return format!("Downloading {tag}…"),
            Step::Finished(_, true) => return format!("Your keyboard is updated to {tag}, and your settings are restored."),
            Step::Finished(_, false) => return self.progress.clone(),
            _ => {}
        }
        if self.cancelling {
            return "Cancelling…".into();
        }
        match self.phase.as_str() {
            "" | "claimed" | "verified" => "Checking the firmware…".into(),
            "backed-up" => "Backing up your settings…".into(),
            // A build without the jump: the agent asks for the keys, in its
            // own words, worded for the running firmware (the menu's place
            // before v0.6.0) and for its keymap (Fn+Esc may be remapped).
            // Every one names Fn+Esc. As the Mac's window (Hutch, 51afb17).
            "awaiting-bootloader" if self.progress.contains("Fn+Esc") => self.progress.clone(),
            "awaiting-bootloader" => "Putting the keyboard in update mode…".into(),
            // ~25 s on Windows (6 ms a 64-byte feature report), against the
            // Mac's 1.6 s.
            "authorized" | "flashing" => format!("Installing {tag}. Don't unplug the keyboard: this takes about half a minute."),
            "flashed" => "Waiting for the keyboard to restart…".into(),
            "restoring" => "Restoring your settings…".into(),
            _ => self.progress.clone(),
        }
    }

    /// The ended update's heading.
    pub fn ended_heading(&self) -> String {
        match (&self.step, self.phase.as_str()) {
            (Step::Finished(_, true), _) => "Your keyboard is updated".into(),
            (_, "done") => "Updated, but your macros weren't restored".into(),
            (_, "cancelled") => "The update was cancelled".into(),
            (_, "refused") => "The update didn't start".into(),
            (_, "held") => "The update is on hold".into(),
            _ => "The update stopped".into(),
        }
    }

    pub fn update_id(&self) -> Option<&str> {
        match &self.step {
            Step::Waiting(id) | Step::Finished(id, _) => Some(id),
            _ => None,
        }
    }
}

/// Cancel, while the erase isn't decided: `ak820 firmware cancel`'s own code,
/// in this process, through the same exclusive decision the agent uses.
/// Before the claim too: it makes the update's directory with the Cancel in
/// it, and the agent answers it cancelled. A Cancel that didn't take is said.
pub fn cancel() {
    if previewing() {
        return;
    }
    let id = {
        let mut u = lock();
        let Step::Waiting(id) = &u.step else { return };
        if u.cancelling {
            return;
        }
        let id = id.clone();
        u.cancelling = true;
        u.cancel_note = None;
        id
    };
    let work = move || {
        let r = ak820_agent::firmware::cli::firmware_cancel(&id);
        log::line(&format!("firmware: cancel {id}: {}", r.as_ref().map(|_| "cancelled".to_string()).unwrap_or_else(|e| e.clone())));
        let mut u = lock();
        u.cancelling = false;
        match r {
            // Which decision stood: the erase's, or the agent's own stop
            // before it (codex, F4's first round, 8).
            Err(e) if e.starts_with("too late to cancel") && e.contains("stopped") => {
                u.cancel_note = Some("The update had already stopped by itself: nothing on the keyboard was erased.".into());
            }
            Err(e) if e.starts_with("too late to cancel") => {
                u.cancel_note = Some("Too late to cancel: the keyboard is already being updated.".into());
            }
            Err(e) => u.cancel_note = Some(format!("Couldn't cancel: {e}")),
            Ok(()) => {
                // The window ended on a busy answer before the Cancel landed:
                // the durable decision is the answer.
                if matches!(&u.step, Step::Finished(fid, _) if *fid == id) && u.phase == "refused" && firmware::cancelled_before_claim(&id) {
                    u.phase = "cancelled".into();
                    u.progress = CANCELLED_TEXT.into();
                }
            }
        }
        drop(u);
        crate::app::poke();
    };
    if std::thread::Builder::new().name("firmware-cancel".into()).spawn(work).is_err() {
        let mut u = lock();
        u.cancelling = false;
        u.cancel_note = Some("Couldn't cancel: no thread for it.".into());
    }
}

/// Reattach (the window opened, or the app started again): to an update the
/// agent runs, to a request not yet taken, else to one that ended held or in
/// a failed restore, so Try Again and Restore Again stay reachable.
pub fn reattach(status: &AgentStatus) {
    let mut u = lock();
    // A preview reaches no real update (codex, F4's second round, 8).
    if u.step != Step::Idle || previewing() {
        return;
    }
    // The newest update stopped on the macros (a relaunch since): its offer
    // is kept, so "Update without my macros" is offered again.
    if u.macros_wont_fit_for.is_none() {
        if let Some(r) = firmware::newest_macro_stop() {
            u.macros_wont_fit_for = Some(offer_key(&r.source_token, &r.tag, &r.flavor));
        }
    }
    let running = status.get("firmware_id").filter(|id| id.starts_with("app-") && firmware::active(status));
    if let Some(id) = running {
        u.step = Step::Waiting(id.to_string());
        u.following = true;
    } else if let Some(id) = firmware::queued_request() {
        // Published and not yet taken (the window closed meanwhile):
        // followed, so its Cancel is there.
        u.step = Step::Waiting(id);
        u.following = true;
    } else if let Some(id) = last_request().filter(|id| {
        // A pointer to nothing at all is forgotten here, on the window's own
        // look: no download of this app's can be publishing meanwhile (the
        // model is idle).
        if !known(id) {
            forget_last_request(id);
        }
        firmware::recoverable().as_deref() != Some(id.as_str()) && known(id)
    }) {
        // The last request this app published, its result not yet seen (the
        // app closed before it ended): followed to its end, so the window
        // says how it ended (codex, F4's first round, 10).
        u.step = Step::Waiting(id);
        u.following = true;
        u.poll();
    } else if let Some(id) = firmware::recoverable() {
        u.step = Step::Waiting(id.clone());
        let queued = firmware::inbox().join(format!("{id}.retry"));
        let seen = txn::read_regular(&queued).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
        let pressed = seen.as_ref().and_then(|v| Some((v.get("phase")?.as_str()?.to_string(), v.get("notes")?.as_u64()? as usize)));
        if let Some((p, n)) = pressed {
            // A Try Again the agent hasn't taken yet: followed, bound to the
            // journal it was pressed for.
            let at = std::fs::metadata(&queued).and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
            u.retry_sent = Some((p, n, at));
            u.following = true;
        } else {
            u.poll();
            if matches!(u.step, Step::Waiting(_)) {
                u.step = Step::Finished(id, false);
            }
        }
    }
}

/// Try Again (a hold) or Restore Again (a failed restore): the agent checks
/// it as recovery would, then finishes from the evidence. The journal the
/// owner saw goes with it (its phase and its notes' count): the agent acts
/// only if it's still that.
pub fn retry() {
    let mut u = lock();
    let Step::Finished(id, _) = &u.step else { return };
    let id = id.clone();
    if previewing() {
        return;
    }
    let inbox = firmware::inbox();
    // The journal's own phase and notes, read now, never the window's words
    // ("refused" for a retry the agent turned down: codex, F4's first round,
    // 8); the agent acts only if it's still that.
    let j = match txn::read_journal(&firmware::state_dir().join(&id)) {
        Ok(j) => j,
        Err(e) => {
            u.cancel_note = Some(format!("Couldn't read the update's record: {e}"));
            return;
        }
    };
    let (phase, notes) = (txn::phase_name(&j.phase).to_string(), j.notes.len());
    // The journal the page showed, and no other: one that moved since (a
    // retry from elsewhere, a second hold) is shown first, and asks for a
    // fresh click (codex, F4's second round, 7).
    if u.seen_journal.as_ref() != Some(&(phase.clone(), notes)) {
        u.cancel_note = Some("The update changed since this page was shown: look at it again before trying again.".into());
        u.step = Step::Waiting(id);
        u.following = true;
        u.retry_sent = None;
        u.poll();
        return;
    }
    let seen = serde_json::json!({ "phase": phase, "notes": notes });
    let published = std::fs::create_dir_all(&inbox).map_err(|e| e.to_string()).and_then(|_| {
        write_then_rename(&inbox.join(format!(".{id}.retry.tmp")), &inbox.join(format!("{id}.retry")), seen.to_string().as_bytes())
    });
    if let Err(e) = published {
        log::line(&format!("firmware: try again {id}: {e}"));
        u.cancel_note = Some(format!("Couldn't ask the agent to try again: {e}"));
        return;
    }
    log::line(&format!("firmware: {} {id}", u.retry_label()));
    u.retry_sent = Some((phase.clone(), notes, SystemTime::now()));
    u.phase = phase;
    u.progress = "Trying again…".into();
    u.cancel_note = None;
    u.step = Step::Waiting(id);
    u.following = true;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn release(json: &str) -> feed::Release {
        serde_json::from_str(json).unwrap()
    }

    const FEED: &str = r#"{"schema": 1, "tag": "v0.7.0", "assets_crc": "5c829f45",
        "builds": [{"flavor": "daily", "file": "ak820pro-via.bin", "token": "0x11111111", "length": 262144, "sha256": "00", "layers": 4, "macro_buffer": 18}],
        "history": [
            {"tag": "v0.7.0", "flavor": "daily", "token": "0x11111111", "assets_crc": "5c829f45"},
            {"tag": "v0.6.0", "flavor": "daily", "token": "0x22222222", "assets_crc": "5c829f45"},
            {"tag": "v0.6.0", "flavor": "fpb", "token": "0x33333333", "assets_crc": "5c829f45"}
        ]}"#;

    #[test]
    fn tokens_parse_as_health_page_6_prints_them() {
        assert_eq!(parse_token("0x8c6de7d9"), Some(0x8c6de7d9));
        assert_eq!(parse_token(" 0X0000ABCD "), Some(0xabcd));
        assert_eq!(parse_token("8c6de7d9"), None, "no prefix, no token");
        assert_eq!(parse_token("0xzz"), None);
    }

    /// The tests' feed, as the window holds it.
    pub fn test_feed() -> FeedCopy {
        FeedCopy { release: release(FEED), text: FEED.into(), sig: String::new() }
    }

    #[test]
    fn an_offer_is_a_newer_release_in_the_same_flavour_or_any_for_a_dev_build() {
        let r = release(FEED);
        assert_eq!(offer_for(&r, "0x22222222"), Some(Offer { tag: "v0.7.0".into(), unknown: false }), "v0.6.0 daily: offered");
        assert_eq!(offer_for(&r, "0x11111111"), None, "already on it");
        assert_eq!(offer_for(&r, "0x33333333"), None, "fpb: the release ships no fpb build");
        assert_eq!(offer_for(&r, "0x265f9aef"), Some(Offer { tag: "v0.7.0".into(), unknown: true }), "a dev build");
        assert_eq!(offer_for(&r, "nonsense"), None);
        assert_eq!(running(&r, "0x33333333"), Some(("v0.6.0".into(), "fpb".into())));
        assert_eq!(running(&r, "0x265f9aef"), None);
    }

    #[test]
    fn the_feeds_file_names_must_be_plain() {
        assert!(plain_name("ak820pro-via.bin").is_ok());
        for bad in ["", ".hidden", "../x.bin", "a/b.bin", "a\\b.bin", "c:x.bin", "x.bin?y", "%2e%2e"] {
            assert!(plain_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn request_ids_are_valid_transaction_names_and_differ() {
        let (a, b) = (new_id(), new_id());
        assert!(a.starts_with("app-") && txn::valid_id(&a), "{a}");
        assert_ne!(a, b);
    }

    fn updater() -> Updater {
        Updater { tag: "v0.7.0".into(), ..Updater::new() }
    }

    #[test]
    fn cancel_is_offered_only_before_the_erase_is_decided() {
        let mut u = updater();
        u.step = Step::Waiting("app-1".into());
        for p in ["", "claimed", "answering", "verified", "backed-up", "awaiting-bootloader"] {
            u.phase = p.into();
            assert!(u.can_cancel(), "{p}");
        }
        for p in ["authorized", "flashing", "flashed", "restoring", "done"] {
            u.phase = p.into();
            assert!(!u.can_cancel(), "{p}");
        }
        u.phase = "claimed".into();
        u.step = Step::Finished("app-1".into(), false);
        assert!(!u.can_cancel(), "an ended update");
    }

    #[test]
    fn the_status_line_says_each_phase_in_the_windows_words() {
        let mut u = updater();
        u.step = Step::Waiting("app-1".into());
        u.phase = "flashing".into();
        assert!(u.status_line().contains("about half a minute"));
        u.phase = "awaiting-bootloader".into();
        // The agent's own words, whichever its keymap and firmware call for.
        for fn_esc in [None, Some(ak820_agent::firmware::keymap::FnEsc { win: false, mac: false })] {
            u.progress = ak820_agent::firmware::hw::update_mode_prompt(Some("v0.5.0"), fn_esc);
            assert_eq!(u.status_line(), u.progress);
        }
        u.progress = "the keyboard is leaving for update mode".into();
        assert_eq!(u.status_line(), "Putting the keyboard in update mode…");
        u.cancelling = true;
        assert_eq!(u.status_line(), "Cancelling…");
        u.step = Step::Finished("app-1".into(), true);
        assert!(u.status_line().starts_with("Your keyboard is updated to v0.7.0"));
        u.step = Step::Downloading;
        assert_eq!(u.status_line(), "Downloading v0.7.0…");
    }
}
