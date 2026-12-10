//! The firmware update's window (the Mac's `FirmwareView.swift`): a task
//! dialog over the main window, in three pages. Before the start, what it
//! does, the screen type for a dev build, and "without my macros" when the
//! last try stopped on them. Under way, the steps, a line for where it
//! stands, and Cancel until the erase is decided. At the end, how it ended,
//! the agent's notes and the backup's folder under Details, and Try Again or
//! Restore Again where the agent can finish it.
//!
//! A timer (the dialog's own, every 200 ms) follows the agent and redraws.
//! Closing the window doesn't stop an update: the Firmware row's "Updating…"
//! opens it again, reattached.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::core::{w, HRESULT, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, IDCANCEL, IDCLOSE};

use crate::firmware;
use crate::fw_update::{self, Step, Updater, STEPS};
use crate::model::AgentStatus;

const UPDATE: i32 = 100;
const CANCEL_UPDATE: i32 = 200;
const RETRY: i32 = 300;
const CHECK_AGAIN: i32 = 400;
const RADIO_DAILY: i32 = 10;
const RADIO_FPB: i32 = 11;

/// The dialog's width, in dialog units: one width for every page, so it
/// doesn't jump between them.
const WIDTH_DLU: u32 = 240;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Intro,
    Steps,
    Ended,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    None,
    Info,
    Warning,
}

/// What a page shows, built from the model: plain data, so it's testable and
/// comparable.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Spec {
    pub kind: Kind,
    pub icon: Icon,
    pub heading: String,
    pub content: String,
    pub radios: Vec<(i32, String)>,
    pub radio: i32,
    pub verification: Option<String>,
    pub verified: bool,
    pub buttons: Vec<(i32, String)>,
    pub default_button: i32,
    pub close_button: bool,
    pub footer: Option<String>,
    pub details: Option<String>,
    pub marquee: bool,
    /// Buttons shown but greyed.
    pub disabled: Vec<i32>,
}

impl Spec {
    /// What only a new page can change: the rest is set in place.
    fn shape(&self) -> impl PartialEq + '_ {
        (
            self.kind,
            self.icon,
            &self.radios,
            &self.verification,
            &self.buttons,
            self.close_button,
            self.footer.is_some(),
            self.details.is_some(),
            self.marquee,
        )
    }
}

/// What the window knows of the keyboard: its build token, read from the
/// board on USB now by a live agent.
#[derive(Clone)]
pub struct Seen {
    /// The agent runs and reports: it's what updates the keyboard.
    pub agent: bool,
    pub token: Option<String>,
    /// The one keyboard on USB: its location and arrival, the request's
    /// source.
    pub keyboard: Option<(String, u64)>,
}

pub fn seen_now() -> Seen {
    let s = AgentStatus::read();
    let live = firmware::agent_running(&s) && s.modified.and_then(|m| m.elapsed().ok()).is_some_and(|a| a < Duration::from_secs(60));
    Seen { agent: live, token: if live { s.current_build_token().map(String::from) } else { None }, keyboard: firmware::the_keyboard() }
}

/// The steps as lines: done, under way, to come, or where it stopped.
fn step_lines(u: &Updater) -> String {
    let (ended, ok) = match u.step {
        Step::Finished(_, ok) => (true, ok),
        _ => (false, false),
    };
    STEPS
        .iter()
        .enumerate()
        .map(|(i, (title, _))| {
            let mark = if ended && !ok && i == u.reached {
                "\u{2717}"
            } else if i < u.reached || (ended && ok) {
                "\u{2713}"
            } else if i == u.reached {
                // the fisheye and the circle: one shape set, one width
                "\u{25C9}"
            } else {
                "\u{25CB}"
            };
            format!("{mark}   {title}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The offer the first page shows, if it shows one: the keyboard's build and
/// the feed it was judged by.
fn on_screen(u: &Updater, seen: &Seen) -> Option<Offered> {
    if !matches!(u.step, Step::Idle | Step::Failed(_)) || !firmware::updates_enabled() {
        return None;
    }
    let (token, feed) = (seen.token.as_ref()?, u.feed.as_ref()?);
    fw_update::offer_for(&feed.release, token)?;
    Some(Offered { token: token.clone(), feed: feed.clone(), keyboard: seen.keyboard.clone() })
}

/// The offer a page shows: the keyboard's build, the feed it was judged
/// by, and the keyboard itself (its port and arrival).
#[derive(Clone)]
struct Offered {
    token: String,
    feed: fw_update::FeedCopy,
    keyboard: Option<(String, u64)>,
}

/// The page for the model as it stands.
pub fn spec(u: &Updater, seen: &Seen, flavor: &str, drop_macros: bool) -> Spec {
    let mut s = Spec {
        kind: Kind::Intro,
        icon: Icon::None,
        heading: String::new(),
        content: String::new(),
        radios: Vec::new(),
        radio: if flavor == "fpb" { RADIO_FPB } else { RADIO_DAILY },
        verification: None,
        verified: drop_macros,
        buttons: Vec::new(),
        default_button: 0,
        close_button: true,
        footer: None,
        details: None,
        marquee: false,
        disabled: Vec::new(),
    };
    match &u.step {
        Step::Idle | Step::Failed(_) => {
            let release = u.feed.as_ref().map(|f| &f.release);
            let offer = if firmware::updates_enabled() {
                release.zip(seen.token.as_deref()).and_then(|(r, t)| fw_update::offer_for(r, t))
            } else {
                None
            };
            let running = release.zip(seen.token.as_deref()).and_then(|(r, t)| fw_update::running(r, t));
            const KEEP: &str = "Your settings and keymap are backed up and restored after the update.\n\nKeep the keyboard plugged in by USB until the update finishes. Its lights and screen go dark while it updates.";
            match (&offer, &seen.token) {
                (Some(o), Some(_)) => {
                    if o.unknown {
                        s.heading = format!("Replace the dev build with {}", o.tag);
                        s.content = format!("You're running a dev build. This replaces it with {}, the latest release.\n\n{KEEP}\n\nYour keyboard's screen:", o.tag);
                        let ships = |f: &str| release.is_some_and(|r| r.builds.iter().any(|b| b.flavor == f));
                        if ships("daily") {
                            s.radios.push((RADIO_DAILY, "Standard".into()));
                        }
                        if ships("fpb") {
                            s.radios.push((RADIO_FPB, "Alternate (upside down or inverted)".into()));
                        }
                        if !s.radios.iter().any(|(id, _)| *id == s.radio) {
                            s.radio = s.radios.first().map_or(RADIO_DAILY, |(id, _)| *id);
                        }
                        s.buttons.push((UPDATE, format!("Replace with {}", o.tag)));
                    } else {
                        s.heading = format!("Update to {}", o.tag);
                        let from = running.as_ref().map_or("an earlier release", |(t, _)| t.as_str());
                        s.content = format!("Your firmware: {from}. This installs {}.\n\n{KEEP}", o.tag);
                        s.buttons.push((UPDATE, "Update".into()));
                    }
                    s.default_button = UPDATE;
                    // A choice, never a gate: unticked, the update tests the
                    // macros again (they may have been trimmed since) and
                    // stops again if they still don't fit.
                    let token = seen.token.as_deref().unwrap_or("");
                    let chosen = if o.unknown { flavor.to_string() } else { running.as_ref().map_or("daily".into(), |(_, f)| f.clone()) };
                    if u.macros_wont_fit_for.as_deref() == Some(fw_update::offer_key(token, &o.tag, &chosen).as_str()) {
                        s.verification = Some(format!("Update without my macros (they don't fit in {}; they stay in the backup)", o.tag));
                    }
                }
                (_, None) if !seen.agent => {
                    s.heading = "Switch AK820 Agent on to update the keyboard".into();
                    s.content = "The agent runs the update: switch it on in the main window, then open this again.".into();
                }
                (_, None) => {
                    s.heading = "Connect the keyboard by USB to check its firmware".into();
                }
                (None, Some(t)) if !firmware::updates_enabled() => {
                    s.heading = "Firmware updates from the app are switched off".into();
                    s.content = running.map(|(tag, _)| format!("Your firmware: {tag}.")).unwrap_or_else(|| format!("Your firmware: build {}.", t.trim_start_matches("0x")));
                }
                (None, Some(_)) if u.feed.is_none() && u.checking => {
                    s.heading = "Checking for new firmware…".into();
                }
                (None, Some(_)) if u.feed.is_none() => {
                    s.heading = "Couldn't check for new firmware".into();
                    s.content = match &u.feed_error {
                        Some(e) => format!("{e}\n\nTry again later."),
                        None => "Try again later.".into(),
                    };
                    s.buttons.push((CHECK_AGAIN, "Check Again".into()));
                }
                (None, Some(t)) => {
                    s.heading = "The keyboard's firmware is up to date".into();
                    s.content = match running {
                        Some((tag, _)) => format!("Your firmware: {tag}."),
                        None => format!("Your firmware: build {}.", t.trim_start_matches("0x")),
                    };
                }
            }
            if let Step::Failed(why) = &u.step {
                s.footer = Some(why.clone());
            }
        }
        Step::Downloading | Step::Waiting(_) => {
            s.kind = Kind::Steps;
            s.heading = if u.tag.is_empty() { "Updating the keyboard's firmware".into() } else { format!("Updating to {}", u.tag) };
            s.content = format!("{}\n\n{}", step_lines(u), u.status_line());
            if let Some(n) = &u.cancel_note {
                s.content.push_str(&format!("\n{n}"));
            }
            s.marquee = true;
            s.close_button = false;
            s.buttons.push((CANCEL_UPDATE, "Cancel Update".into()));
            if !u.can_cancel() || u.cancelling {
                s.disabled.push(CANCEL_UPDATE);
            }
        }
        Step::Finished(id, ok) => {
            s.kind = Kind::Ended;
            s.heading = u.ended_heading();
            s.icon = if *ok || u.phase == "cancelled" { Icon::Info } else { Icon::Warning };
            s.content = format!("{}\n\n{}", step_lines(u), u.status_line());
            if let Some(n) = &u.cancel_note {
                s.content.push_str(&format!("\n{n}"));
            }
            let mut d = format!("Update {id}");
            for n in &u.notes {
                d.push('\n');
                d.push_str(n);
            }
            let backup = firmware::state_dir().join(id).join("backup");
            if backup.exists() {
                d.push_str(&format!("\nBackup: {}", backup.display()));
            }
            s.details = Some(d);
            if u.can_retry() {
                s.buttons.push((RETRY, u.retry_label().into()));
            }
        }
    }
    s
}

// ---- The task dialog -------------------------------------------------------

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A page's strings and buttons, kept alive while the dialog shows it.
struct Page {
    _strings: Vec<Vec<u16>>,
    _buttons: Vec<TASKDIALOG_BUTTON>,
    _radios: Vec<TASKDIALOG_BUTTON>,
    config: TASKDIALOGCONFIG,
}

fn build(spec: &Spec, owner: HWND) -> Box<Page> {
    let mut strings: Vec<Vec<u16>> = Vec::new();
    let mut keep = |s: &str| -> PCWSTR {
        strings.push(wz(s));
        PCWSTR(strings.last().unwrap().as_ptr())
    };
    let opt = |s: &Option<String>, keep: &mut dyn FnMut(&str) -> PCWSTR| s.as_deref().map_or(PCWSTR::null(), keep);
    let heading = keep(&spec.heading);
    let content = if spec.content.is_empty() { PCWSTR::null() } else { keep(&spec.content) };
    let verification = opt(&spec.verification, &mut keep);
    let footer = opt(&spec.footer, &mut keep);
    let details = opt(&spec.details, &mut keep);
    let (expanded_ctl, collapsed_ctl) = if spec.details.is_some() { (keep("Hide details"), keep("Details")) } else { (PCWSTR::null(), PCWSTR::null()) };
    let buttons: Vec<TASKDIALOG_BUTTON> =
        spec.buttons.iter().map(|(id, label)| TASKDIALOG_BUTTON { nButtonID: *id, pszButtonText: keep(label) }).collect();
    let radios: Vec<TASKDIALOG_BUTTON> =
        spec.radios.iter().map(|(id, label)| TASKDIALOG_BUTTON { nButtonID: *id, pszButtonText: keep(label) }).collect();
    let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_CALLBACK_TIMER;
    if spec.marquee {
        flags |= TDF_SHOW_MARQUEE_PROGRESS_BAR;
    }
    if spec.verified && spec.verification.is_some() {
        flags |= TDF_VERIFICATION_FLAG_CHECKED;
    }
    if spec.details.is_some() {
        flags |= TDF_EXPAND_FOOTER_AREA;
    }
    let main_icon = match spec.icon {
        Icon::None => PCWSTR::null(),
        Icon::Info => TD_INFORMATION_ICON,
        Icon::Warning => TD_WARNING_ICON,
    };
    let mut page = Box::new(Page {
        _strings: Vec::new(),
        _buttons: buttons,
        _radios: radios,
        config: TASKDIALOGCONFIG::default(),
    });
    page.config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: flags,
        dwCommonButtons: if spec.close_button { TDCBF_CLOSE_BUTTON } else { TASKDIALOG_COMMON_BUTTON_FLAGS(0) },
        pszWindowTitle: w!("Update Keyboard Firmware"),
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: main_icon },
        pszMainInstruction: heading,
        pszContent: content,
        cButtons: page._buttons.len() as u32,
        pButtons: if page._buttons.is_empty() { std::ptr::null() } else { page._buttons.as_ptr() },
        nDefaultButton: if spec.default_button != 0 { spec.default_button } else if spec.close_button { IDCLOSE.0 } else { 0 },
        cRadioButtons: page._radios.len() as u32,
        pRadioButtons: if page._radios.is_empty() { std::ptr::null() } else { page._radios.as_ptr() },
        nDefaultRadioButton: spec.radio,
        pszVerificationText: verification,
        pszExpandedInformation: details,
        pszExpandedControlText: expanded_ctl,
        pszCollapsedControlText: collapsed_ctl,
        Anonymous2: TASKDIALOGCONFIG_1 { pszFooterIcon: if spec.footer.is_some() { TD_WARNING_ICON } else { PCWSTR::null() } },
        pszFooter: footer,
        pfCallback: Some(callback),
        lpCallbackData: 0,
        cxWidth: WIDTH_DLU,
        ..Default::default()
    };
    // The strings moved into the page last: their buffers' addresses don't
    // move with the Vec that holds them.
    page._strings = strings;
    page
}

struct Dialog {
    hwnd: HWND,
    owner: HWND,
    shown: Option<Spec>,
    page: Option<Box<Page>>,
    /// The texts set in place, kept alive.
    texts: Vec<Vec<u16>>,
    flavor: String,
    drop_macros: bool,
    seen: Seen,
    seen_at: Instant,
    /// The offer the page shows (the keyboard's build and the feed as it
    /// was): what Update installs, never the feed as it is at the click.
    offered: Option<Offered>,
    /// The keyboard (its build and its port and arrival) the page's choices
    /// were made for.
    choices_for: Option<(String, Option<(String, u64)>)>,
    polled_at: Instant,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Dialog) -> R) -> Option<R> {
    DIALOG.with(|d| d.borrow_mut().as_mut().map(f))
}

fn send(hwnd: HWND, msg: TASKDIALOG_MESSAGES, wparam: usize, lparam: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg.0 as u32, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

/// Follow the agent, then bring the page up to date: a new page when its
/// shape changed, else its texts and buttons in place. Never with a borrow
/// held across a message to the dialog (a navigation calls back at once).
fn refresh(force_seen: bool) {
    let Some((hwnd, owner, due_seen, due_poll)) = with(|d| {
        (d.hwnd, d.owner, force_seen || d.seen_at.elapsed() >= Duration::from_secs(1), d.polled_at.elapsed() >= Duration::from_millis(500))
    }) else {
        return;
    };
    if hwnd.is_invalid() {
        return;
    }
    if due_seen {
        let seen = seen_now();
        with(|d| {
            d.seen = seen;
            d.seen_at = Instant::now();
        });
    }
    if due_poll {
        {
            let mut u = fw_update::lock();
            if u.following {
                u.poll();
            }
        }
        with(|d| d.polled_at = Instant::now());
    }
    // The page's choices (the screen type, "without my macros") belong to
    // the keyboard they were made for: another keyboard (another arrival,
    // even of the same build at the same port) gets them back at their
    // defaults on a new page, never inherits them (codex, F4's third round,
    // 1). The reset, the page and the offer it shows all come from one look
    // at the model, under one hold of its lock (codex, F4's fourth round, 1).
    let Some(seen) = with(|d| d.seen.clone()) else { return };
    let (want, offered, shown) = {
        let u = fw_update::lock();
        let offered = on_screen(&u, &seen);
        let key = offered.as_ref().map(|o| (o.token.clone(), o.keyboard.clone()));
        let default_flavor = offered
            .as_ref()
            .and_then(|o| fw_update::running(&o.feed.release, &o.token))
            .map_or_else(|| "daily".to_string(), |(_, f)| f);
        let Some((flavor, drop_macros, shown)) = with(|d| {
            if key.is_some() && d.choices_for != key {
                d.choices_for = key;
                d.flavor = default_flavor;
                d.drop_macros = false;
                d.shown = None;
            }
            (d.flavor.clone(), d.drop_macros, d.shown.clone())
        }) else {
            return;
        };
        (spec(&u, &seen, &flavor, drop_macros), offered, shown)
    };
    if shown.as_ref().map(|s| s.shape() != want.shape()).unwrap_or(true) {
        let page = build(&want, owner);
        let cfg: *const TASKDIALOGCONFIG = &page.config;
        // The page stays alive through the navigation and after it.
        with(|d| {
            d.shown = Some(want.clone());
            d.offered = offered;
        });
        let old = with(|d| d.page.replace(page)).flatten();
        send(hwnd, TDM_NAVIGATE_PAGE, 0, cfg as isize);
        drop(old);
        after_page(hwnd, &want);
        return;
    }
    let shown = shown.unwrap();
    let set = |element: TASKDIALOG_ELEMENTS, old: &str, new: &str| {
        if old != new {
            let t = wz(new);
            let p = t.as_ptr() as isize;
            with(|d| d.texts.push(t));
            send(hwnd, TDM_SET_ELEMENT_TEXT, element.0 as usize, p);
        }
    };
    set(TDE_MAIN_INSTRUCTION, &shown.heading, &want.heading);
    set(TDE_CONTENT, &shown.content, &want.content);
    set(TDE_FOOTER, shown.footer.as_deref().unwrap_or(""), want.footer.as_deref().unwrap_or(""));
    set(TDE_EXPANDED_INFORMATION, shown.details.as_deref().unwrap_or(""), want.details.as_deref().unwrap_or(""));
    if shown.disabled != want.disabled {
        for (id, _) in &want.buttons {
            send(hwnd, TDM_ENABLE_BUTTON, *id as usize, (!want.disabled.contains(id)) as isize);
        }
    }
    with(|d| {
        // Only the last few in-place texts need to live on.
        if d.texts.len() > 16 {
            d.texts.drain(..d.texts.len() - 8);
        }
        d.shown = Some(want);
        d.offered = offered;
    });
}

/// What a new page needs once it's up: its marquee running, its greyed
/// buttons.
fn after_page(hwnd: HWND, spec: &Spec) {
    if spec.marquee {
        send(hwnd, TDM_SET_PROGRESS_BAR_MARQUEE, 1, 30);
    }
    for id in &spec.disabled {
        send(hwnd, TDM_ENABLE_BUTTON, *id as usize, 0);
    }
}

unsafe extern "system" fn callback(hwnd: HWND, msg: TASKDIALOG_NOTIFICATIONS, wparam: WPARAM, _lparam: LPARAM, _data: isize) -> HRESULT {
    match msg {
        TDN_CREATED => {
            let spec = with(|d| {
                d.hwnd = hwnd;
                d.shown.clone()
            })
            .flatten();
            if let Some(s) = spec {
                after_page(hwnd, &s);
            }
            S_OK
        }
        TDN_TIMER => {
            refresh(false);
            S_OK
        }
        TDN_RADIO_BUTTON_CLICKED => {
            let flavor = if wparam.0 as i32 == RADIO_FPB { "fpb" } else { "daily" };
            with(|d| d.flavor = flavor.into());
            S_OK
        }
        TDN_VERIFICATION_CLICKED => {
            with(|d| d.drop_macros = wparam.0 != 0);
            S_OK
        }
        TDN_BUTTON_CLICKED => {
            let id = wparam.0 as i32;
            match id {
                UPDATE => {
                    // What the page shows, as it showed it.
                    let Some((flavor, drop_macros, offered)) = with(|d| (d.flavor.clone(), d.drop_macros, d.offered.clone())) else { return S_FALSE };
                    if let Some(Offered { token, feed, keyboard }) = offered {
                        if let Some(o) = fw_update::offer_for(&feed.release, &token) {
                            // The running build's flavour for a released one;
                            // the owner's pick for a dev build.
                            let flavor = if o.unknown { flavor } else { fw_update::running(&feed.release, &token).map_or("daily".into(), |(_, f)| f) };
                            let macros_ok = drop_macros
                                && fw_update::lock().macros_wont_fit_for.as_deref() == Some(fw_update::offer_key(&token, &o.tag, &flavor).as_str());
                            fw_update::start(&fw_update::Chosen {
                                token,
                                feed,
                                keyboard,
                                flavor,
                                unknown_confirmed: o.unknown,
                                macros_dropped_ok: macros_ok,
                                clicked: ak820_agent::firmware::txn::unix_now(),
                            });
                        }
                    }
                    refresh(true);
                    S_FALSE
                }
                CANCEL_UPDATE => {
                    fw_update::cancel();
                    refresh(false);
                    S_FALSE
                }
                RETRY => {
                    fw_update::retry();
                    refresh(false);
                    S_FALSE
                }
                CHECK_AGAIN => {
                    fw_update::check_feed(true);
                    refresh(true);
                    S_FALSE
                }
                // Close, the title bar's X and Esc: the window goes, an
                // update doesn't.
                x if x == IDCLOSE.0 || x == IDCANCEL.0 => S_OK,
                _ => S_FALSE,
            }
        }
        TDN_DESTROYED => {
            with(|d| d.hwnd = HWND::default());
            S_OK
        }
        _ => S_OK,
    }
}

/// Open the window over `owner` and run it until it closes (modal: the main
/// window waits). Reattaches first, to an update the agent runs, a request
/// not yet taken, or one the owner can finish.
pub fn show(owner: HWND) {
    if DIALOG.with(|d| d.borrow().is_some()) {
        return;
    }
    let status = AgentStatus::read();
    fw_update::reattach(&status);
    fw_update::check_feed(false);
    let seen = seen_now();
    let flavor = {
        let u = fw_update::lock();
        u.feed
            .as_ref()
            .zip(seen.token.as_deref())
            .and_then(|(f, t)| fw_update::running(&f.release, t))
            .map_or("daily".to_string(), |(_, f)| f)
    };
    let (first, offered) = {
        let u = fw_update::lock();
        (spec(&u, &seen, &flavor, false), on_screen(&u, &seen))
    };
    let page = build(&first, owner);
    let cfg: *const TASKDIALOGCONFIG = &page.config;
    DIALOG.with(|d| {
        *d.borrow_mut() = Some(Dialog {
            hwnd: HWND::default(),
            owner,
            shown: Some(first),
            page: Some(page),
            texts: Vec::new(),
            flavor,
            drop_macros: false,
            seen,
            seen_at: Instant::now(),
            choices_for: offered.as_ref().map(|o| (o.token.clone(), o.keyboard.clone())),
            offered,
            polled_at: Instant::now() - Duration::from_secs(1),
        })
    });
    let r = unsafe { TaskDialogIndirect(cfg, None, None, None) };
    if let Err(e) = r {
        crate::log::line(&format!("the firmware window: {e}"));
    }
    // What the window last showed: an end is acknowledged only if its page
    // was on screen (the model may have ended a moment after the last page
    // was drawn; codex, F4's third round).
    let last = DIALOG.with(|d| d.borrow_mut().take()).and_then(|d| d.shown).map(|s| s.kind);
    // Closed on an ended update it showed, or one that never began: cleared,
    // as Close does on the Mac; one under way, or an end not yet shown, is
    // followed again when it reopens (the Firmware row's "Result…").
    let mut u = fw_update::lock();
    let showed_end = last == Some(Kind::Ended);
    if matches!(u.step, Step::Idle | Step::Failed(_)) || (matches!(u.step, Step::Finished(..)) && showed_end) {
        u.reset();
    }
    drop(u);
    crate::app::poke();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updater(step: Step) -> Updater {
        let mut u = Updater::new();
        u.step = step;
        u.tag = "v0.7.0".into();
        u.feed = Some(fw_update::tests::test_feed());
        u
    }

    fn seen(token: Option<&str>) -> Seen {
        Seen { agent: true, token: token.map(String::from), keyboard: None }
    }

    #[test]
    fn a_dev_build_is_offered_the_latest_with_the_screen_to_pick() {
        let s = spec(&updater(Step::Idle), &seen(Some("0x265f9aef")), "daily", false);
        assert_eq!(s.kind, Kind::Intro);
        assert_eq!(s.heading, "Replace the dev build with v0.7.0");
        assert_eq!(s.buttons, vec![(UPDATE, "Replace with v0.7.0".to_string())]);
        // the test release ships the daily build alone
        assert_eq!(s.radios, vec![(RADIO_DAILY, "Standard".to_string())]);
        assert_eq!(s.verification, None);
    }

    #[test]
    fn a_released_build_is_offered_the_newer_release_and_a_failure_is_said() {
        let mut u = updater(Step::Failed("Connect exactly one AK820 Pro by USB, then try again.".into()));
        let s = spec(&u, &seen(Some("0x22222222")), "daily", false);
        assert_eq!(s.heading, "Update to v0.7.0");
        assert!(s.content.starts_with("Your firmware: v0.6.0. This installs v0.7.0."), "{}", s.content);
        assert!(s.radios.is_empty());
        assert_eq!(s.footer.as_deref(), Some("Connect exactly one AK820 Pro by USB, then try again."));
        // the macros: offered for this very offer only
        u.macros_wont_fit_for = Some(fw_update::offer_key("0x22222222", "v0.7.0", "daily"));
        assert!(spec(&u, &seen(Some("0x22222222")), "daily", false).verification.is_some());
        u.macros_wont_fit_for = Some(fw_update::offer_key("0x22222222", "v0.6.9", "daily"));
        assert!(spec(&u, &seen(Some("0x22222222")), "daily", false).verification.is_none());
    }

    #[test]
    fn without_a_keyboard_or_a_feed_nothing_is_offered() {
        let s = spec(&updater(Step::Idle), &seen(None), "daily", false);
        assert_eq!(s.heading, "Connect the keyboard by USB to check its firmware");
        assert!(s.buttons.is_empty());
        let off = spec(&updater(Step::Idle), &Seen { agent: false, token: None, keyboard: None }, "daily", false);
        assert_eq!(off.heading, "Switch AK820 Agent on to update the keyboard");
        let mut u = updater(Step::Idle);
        u.feed = None;
        u.feed_error = Some("firmware-release.json: HTTP 404".into());
        let s = spec(&u, &seen(Some("0x22222222")), "daily", false);
        assert_eq!(s.heading, "Couldn't check for new firmware");
        assert_eq!(s.buttons, vec![(CHECK_AGAIN, "Check Again".to_string())]);
        let s = spec(&updater(Step::Idle), &seen(Some("0x11111111")), "daily", false);
        assert_eq!(s.heading, "The keyboard's firmware is up to date");
    }

    #[test]
    fn the_steps_page_marks_its_steps_and_holds_cancel_past_the_decision() {
        let mut u = updater(Step::Waiting("app-1-2".into()));
        u.phase = "awaiting-bootloader".into();
        u.reached = 2;
        let s = spec(&u, &seen(Some("0x22222222")), "daily", false);
        assert_eq!(s.kind, Kind::Steps);
        assert!(s.marquee && !s.close_button);
        let lines: Vec<&str> = s.content.lines().collect();
        assert!(lines[0].starts_with('\u{2713}') && lines[1].starts_with('\u{2713}'), "{lines:?}");
        assert!(lines[2].starts_with('\u{25C9}') && lines[3].starts_with('\u{25CB}'), "{lines:?}");
        assert!(s.disabled.is_empty(), "Cancel is offered before the erase is decided");
        u.phase = "flashing".into();
        u.reached = 3;
        assert_eq!(spec(&u, &seen(None), "daily", false).disabled, vec![CANCEL_UPDATE]);
        u.phase = "backed-up".into();
        u.cancelling = true;
        assert_eq!(spec(&u, &seen(None), "daily", false).disabled, vec![CANCEL_UPDATE], "greyed while its Cancel runs");
    }

    #[test]
    fn the_end_says_how_it_ended_with_the_details() {
        let mut u = updater(Step::Finished("app-1-2".into(), true));
        u.phase = "done".into();
        u.reached = 5;
        u.notes = vec!["restored the keymap".into()];
        let s = spec(&u, &seen(None), "daily", false);
        assert_eq!((s.kind, s.icon), (Kind::Ended, Icon::Info));
        assert_eq!(s.heading, "Your keyboard is updated");
        assert!(s.content.lines().take(6).all(|l| l.starts_with('\u{2713}')), "{}", s.content);
        assert!(s.details.as_deref().is_some_and(|d| d.starts_with("Update app-1-2\nrestored the keymap")));
        u.step = Step::Finished("app-1-2".into(), false);
        u.phase = "failed".into();
        u.reached = 3;
        u.progress = "The update stopped: the keyboard didn't come back".into();
        let s = spec(&u, &seen(None), "daily", false);
        assert_eq!((s.icon, s.heading.as_str()), (Icon::Warning, "The update stopped"));
        assert!(s.content.lines().nth(3).is_some_and(|l| l.starts_with('\u{2717}')), "{}", s.content);
        assert!(s.content.ends_with("The update stopped: the keyboard didn't come back"));
    }

    #[test]
    fn only_a_change_of_shape_takes_a_new_page() {
        let mut u = updater(Step::Waiting("app-1-2".into()));
        u.phase = "claimed".into();
        let a = spec(&u, &seen(None), "daily", false);
        u.phase = "backed-up".into();
        u.reached = 1;
        let b = spec(&u, &seen(None), "daily", false);
        assert!(a.shape() == b.shape() && a.content != b.content);
        u.step = Step::Finished("app-1-2".into(), true);
        let c = spec(&u, &seen(None), "daily", false);
        assert!(a.shape() != c.shape());
    }
}
