//! Read MPRIS and desktop session state directly over D-Bus on a worker thread.
use gio::prelude::*;
use glib::variant::{ObjectPath, ToVariant};
use glib::Variant;
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::media::{Health, MediaSource};
use crate::smtc::{self, SessionFacts, Snapshot, Status, Timeline};

const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
type Properties = HashMap<String, Variant>;

#[derive(Default, serde::Serialize)]
struct Reading {
    sessions: Vec<Player>,
    error: Option<String>,
    idle_ms: Option<u64>,
    session_active: bool,
}

#[derive(serde::Serialize)]
struct Player {
    name: String,
    title: String,
    artist: String,
    state: String,
    position_us: i64,
    duration_us: i64,
}

impl From<Player> for SessionFacts {
    fn from(player: Player) -> Self {
        Self {
            app_id: player.name,
            title: player.title,
            artist: player.artist,
            status: match player.state.as_str() {
                "Playing" => Status::Playing,
                "Paused" => Status::Paused,
                _ => Status::Other,
            },
            timeline: Some(Timeline {
                start_ticks: 0,
                end_ticks: player.duration_us.saturating_mul(10),
                position_ticks: player.position_us.saturating_mul(10),
                age_s: None,
            }),
            is_current: false,
        }
    }
}

type Endpoint<'a> = (&'a str, &'a str, &'a str, &'a str);

fn call<T: glib::variant::FromVariant>(
    conn: &gio::DBusConnection,
    (name, path, interface, method): Endpoint<'_>,
    args: Option<&Variant>,
    timeout: i32,
    cancel: &gio::Cancellable,
) -> Result<T, String> {
    conn.call_sync(
        Some(name), path, interface, method, args, None, gio::DBusCallFlags::NONE, timeout,
        Some(cancel),
    )
    .map_err(|err| err.to_string())?
    .get::<T>()
    .ok_or_else(|| format!("{interface}.{method} returned an unexpected D-Bus type"))
}

fn property<T: glib::variant::FromVariant>(properties: &Properties, name: &str) -> Option<T> {
    properties.get(name)?.get::<T>()
}

fn player(conn: &gio::DBusConnection, name: String, cancel: &gio::Cancellable) -> Option<Player> {
    let (properties,): (Properties,) = call(
        conn, (&name, "/org/mpris/MediaPlayer2", PROPERTIES, "GetAll"),
        Some(&(PLAYER,).to_variant()), 500, cancel,
    ).ok()?;
    let metadata = property::<Properties>(&properties, "Metadata").unwrap_or_default();
    let title = property::<String>(&metadata, "xesam:title").unwrap_or_default();
    let artists = property::<Vec<String>>(&metadata, "xesam:artist").unwrap_or_default();
    Some(Player {
        name,
        title: title.chars().take(4096).collect(),
        artist: artists.join(", ").chars().take(4096).collect(),
        state: property(&properties, "PlaybackStatus").unwrap_or_else(|| "Stopped".into()),
        position_us: property::<i64>(&properties, "Position").unwrap_or_default().max(0),
        duration_us: property::<i64>(&metadata, "mpris:length").unwrap_or_default().max(0),
    })
}

fn session_active(cancel: &gio::Cancellable) -> Option<bool> {
    let conn = gio::bus_get_sync(gio::BusType::System, Some(cancel)).ok()?;
    let service = "org.freedesktop.login1";
    let user_path = format!("/org/freedesktop/login1/user/_{}", unsafe { libc::getuid() });
    let (display,): (Variant,) = call(
        &conn, (service, &user_path, PROPERTIES, "Get"),
        Some(&("org.freedesktop.login1.User", "Display").to_variant()), 300, cancel,
    ).ok()?;
    let (_, path): (String, ObjectPath) = display.get()?;
    let (properties,): (Properties,) = call(
        &conn, (service, path.as_str(), PROPERTIES, "GetAll"),
        Some(&("org.freedesktop.login1.Session",).to_variant()), 300, cancel,
    ).ok()?;
    Some(property::<bool>(&properties, "Active")? && !property::<bool>(&properties, "LockedHint")?)
}

fn read(cancel: &gio::Cancellable) -> Result<Reading, String> {
    let conn = gio::bus_get_sync(gio::BusType::Session, Some(cancel)).map_err(|err| err.to_string())?;
    let dbus = "org.freedesktop.DBus";
    let (mut names,): (Vec<String>,) = call(
        &conn, (dbus, "/org/freedesktop/DBus", dbus, "ListNames"), None, 1000, cancel,
    )?;
    names.sort_unstable();
    // A player can disappear between discovery and GetAll.
    let sessions = names.into_iter().filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
        .take(16).filter_map(|name| player(&conn, name, cancel)).collect();
    let idle_interface = "org.gnome.Mutter.IdleMonitor";
    let idle = call::<(u64,)>(
        &conn, (idle_interface, "/org/gnome/Mutter/IdleMonitor/Core", idle_interface, "GetIdletime"),
        None, 300, cancel,
    );
    Ok(Reading {
        sessions,
        idle_ms: idle.ok().map(|(ms,)| ms),
        session_active: session_active(cancel).unwrap_or(false),
        error: None,
    })
}

pub(super) fn probe() -> Result<String, String> {
    let reading = read(&gio::Cancellable::new()).unwrap_or_else(|error| Reading {
        error: Some(error),
        ..Reading::default()
    });
    serde_json::to_string(&reading).map_err(|err| err.to_string())
}

#[derive(Default)]
struct Shared {
    snapshot: Snapshot,
    health: Health,
    observed: Option<Instant>,
}

pub struct Mpris {
    state: Arc<Mutex<Shared>>,
    stop: mpsc::Sender<()>,
    cancel: gio::Cancellable,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Mpris {
    pub fn spawn(interval: Duration) -> Result<Self, String> {
        let state = Arc::new(Mutex::new(Shared::default()));
        let shared = state.clone();
        let (stop, stopped) = mpsc::channel();
        let cancel = gio::Cancellable::new();
        let worker_cancel = cancel.clone();
        let thread = std::thread::Builder::new().name("mpris".into()).spawn(move || loop {
            let result = read(&worker_cancel);
            {
                let mut state = shared.lock().unwrap();
                state.health.polls += 1;
                match result {
                    Ok(reading) => {
                        super::lock_lights::observe(reading.idle_ms, reading.session_active);
                        let facts: Vec<_> = reading.sessions.into_iter().map(SessionFacts::from).collect();
                        state.snapshot = smtc::snapshot(&facts);
                        state.observed = Some(Instant::now());
                        state.health.last_poll_ok = true;
                        state.health.last_error = None;
                    }
                    Err(error) => {
                        state.health.failures += 1;
                        state.health.last_poll_ok = false;
                        state.health.last_error = Some(error);
                    }
                }
            }
            if !matches!(stopped.recv_timeout(interval), Err(mpsc::RecvTimeoutError::Timeout)) {
                break;
            }
        }).map_err(|error| error.to_string())?;
        Ok(Self { state, stop, cancel, thread: Some(thread) })
    }
}

impl MediaSource for Mpris {
    fn latest(&self) -> (Snapshot, Health) {
        let state = self.state.lock().unwrap();
        let mut health = state.health.clone();
        health.stale_for = state.observed.map(|at| at.elapsed());
        if health.stale_for.is_some_and(|age| age > Duration::from_secs(15)) {
            health.last_poll_ok = false;
            health.last_error = Some("MPRIS has not refreshed for 15 seconds".into());
        }
        (state.snapshot.clone(), health)
    }
}

impl Drop for Mpris {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
