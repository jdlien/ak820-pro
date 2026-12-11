//! The native Linux window uses the same service and firmware coordinator as
//! the command line. GTK widgets stay on the main thread.
mod firmware;
mod settings;

use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use super::{device, service, state_dir};

const APPLICATION_ID: &str = "io.github.jdlien.ak820pro.linux";

#[derive(Default)]
struct Status {
    fields: HashMap<String, String>,
    running: bool,
    usb: bool,
    receiver: bool,
}

impl Status {
    fn read() -> Self {
        Self {
            fields: crate::status::read(&state_dir().join("ak820-agent.status"))
                .unwrap_or_default().into_iter().collect(),
            running: service::active(),
            usb: device::candidates(false).is_ok_and(|devices| !devices.is_empty()),
            receiver: device::candidates(true).is_ok_and(|devices| !devices.is_empty()),
        }
    }

    fn get(&self, key: &str) -> &str {
        self.fields.get(key).map(String::as_str).unwrap_or_default()
    }

    fn updating(&self) -> bool {
        self.get("firmware_active") == "yes"
    }

    fn clock(&self) -> String {
        if !self.running {
            return "Not syncing".into();
        }
        if self.get("transport") == "radio" {
            return match self.get("radio_clock") {
                "" => "Receiver timing not configured",
                "on" if self.get("radio_clock_applied").parse::<u64>().unwrap_or(0) > 0 =>
                    "Synced over 2.4 GHz",
                "on" => "Waiting for receiver clock ownership",
                state => state,
            }.into();
        }
        self.get("clock_last_offset_ms").parse::<f64>()
            .map(|offset| format!("In sync ({:.0} ms)", offset.abs()))
            .unwrap_or_else(|_| "Waiting for a sync".into())
    }
}

struct Row {
    container: gtk::Box,
    title: gtk::Label,
    value: gtk::Label,
}

impl Row {
    fn new(group: &gtk::Box, icon: &str, tint: &str, name: &str, value: &str) -> Self {
        if !group.children().is_empty() {
            group.add(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let container = horizontal(10);
        container.style_context().add_class("agent-row");
        let tile = gtk::Image::from_icon_name(Some(icon), gtk::IconSize::Menu);
        tile.style_context().add_class("agent-tile");
        tile.style_context().add_class(tint);
        let title = label(name);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let output = gtk::Label::new(Some(value));
        output.set_xalign(1.0);
        output.bind_property("label", &output, "tooltip-text").sync_create().build();
        output.set_ellipsize(gtk::pango::EllipsizeMode::End);
        output.style_context().add_class("agent-muted");
        container.pack_start(&tile, false, false, 0);
        container.pack_start(&title, value.is_empty() && name == "Nothing playing", true, 0);
        container.pack_start(&output, true, true, 0);
        group.add(&container);
        Self { container, title, value: output }
    }

    fn button(&self, text: &str, full_name: &str) -> gtk::Button {
        let button = gtk::Button::with_label(text);
        button.set_tooltip_text(Some(full_name));
        self.container.pack_end(&button, false, false, 0);
        button
    }
}

struct Panel {
    window: gtk::ApplicationWindow,
    running: gtk::Label,
    toggle: gtk::Switch,
    warning: gtk::Label,
    keyboard: Row,
    receiver: gtk::Button,
    caps_lock: gtk::Button,
    playing: Row,
    clock: Row,
    sync: gtk::Button,
    customize: gtk::Button,
    gif_edit: gtk::Button,
    firmware: Row,
    details: gtk::Button,
    bluetooth: Row,
    updates: Row,
    check: gtk::Button,
    busy: Cell<bool>,
    refreshing: Cell<bool>,
    status: RefCell<Status>,
    release: RefCell<Option<firmware::SignedRelease>>,
}

pub(super) fn run() -> Result<(), String> {
    let app = gtk::Application::new(Some(APPLICATION_ID), gio::ApplicationFlags::FLAGS_NONE);
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            Panel::open(app);
        }
    });
    let exit = app.run_with_args::<&str>(&[]);
    if exit == glib::ExitCode::SUCCESS {
        Ok(())
    } else {
        Err(format!("AK820 Agent window exited with {exit:?}"))
    }
}

impl Panel {
    fn open(app: &gtk::Application) {
        use gtk::Orientation::Vertical;
        let window = gtk::ApplicationWindow::new(app);
        window.set_title("AK820 Agent");
        window.set_default_size(560, 480);
        window.set_resizable(true);
        window.set_icon_name(Some("ak820-agent"));
        let css = gtk::CssProvider::new();
        if css.load_from_data(STYLE.as_bytes()).is_ok() {
            if let Some(screen) = gtk::gdk::Screen::default() {
                gtk::StyleContext::add_provider_for_screen(
                    &screen, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
                );
            }
        }

        let body = gtk::Box::new(Vertical, 14);
        body.set_border_width(16);
        let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
        scroll.add(&body);
        window.add(&scroll);
        let header = horizontal(12);
        let icon_bytes = include_bytes!("../../packaging/windows/AK820Agent-256.png");
        let icon = gtk::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(icon_bytes))
            .ok().and_then(|image| image.scale_simple(44, 44, gtk::gdk_pixbuf::InterpType::Bilinear));
        header.pack_start(&gtk::Image::from_pixbuf(icon.as_ref()), false, false, 0);
        let heading = gtk::Box::new(Vertical, 2);
        let title = label("AK820 Agent");
        title.style_context().add_class("agent-title");
        let running = label("Checking…");
        running.style_context().add_class("agent-muted");
        heading.add(&title);
        heading.add(&running);
        header.pack_start(&heading, true, true, 0);
        let toggle = gtk::Switch::new();
        toggle.set_valign(gtk::Align::Center);
        header.pack_end(&toggle, false, false, 0);
        body.add(&header);
        let warning = wrap_label("");
        warning.style_context().add_class("agent-warning");
        warning.set_no_show_all(true);
        body.add(&warning);

        let group = gtk::Box::new(Vertical, 0);
        group.style_context().add_class("agent-group");
        let keyboard = Row::new(&group, "input-keyboard-symbolic", "agent-blue", "Keyboard", "");
        let settings = keyboard.button("Settings", "Open keyboard settings");
        let fixes = Row::new(&group, "preferences-system-symbolic", "agent-blue", "Linux fixes", "");
        let receiver = fixes.button("Receiver sleep fix", "Receiver sleep fix");
        let caps_lock = fixes.button("Caps Lock fix", "Linux Caps Lock fix");
        let playing = Row::new(&group, "audio-x-generic-symbolic", "agent-pink", "Nothing playing", "");
        let clock = Row::new(&group, "preferences-system-time-symbolic", "agent-orange", "Clock", "Not syncing");
        let sync = clock.button("Sync now", "Sync keyboard clock now");
        let lighting = Row::new(&group, "starred-symbolic", "agent-purple", "Lighting", "Effects and colors");
        let customize = lighting.button("Customize", "Customize keyboard lighting");
        let gif = Row::new(&group, "image-x-generic-symbolic", "agent-pink", "GIF", "Keyboard screen");
        let gif_edit = gif.button("Edit…", "Edit keyboard GIF");
        let firmware = Row::new(&group, "emblem-ok-symbolic", "agent-green", "Firmware", "Connect by USB to check");
        let details = firmware.button("Details…", "Keyboard firmware details");
        body.add(&group);

        let group = gtk::Box::new(Vertical, 0);
        group.style_context().add_class("agent-group");
        let bluetooth = Row::new(&group, "bluetooth-symbolic", "agent-purple", "Bluetooth", "Checking…");
        let updates = Row::new(&group, "software-update-available-symbolic", "agent-gray", "Updates", "Checking…");
        let check = updates.button("Check", "Check for updates");
        body.add(&group);

        let links = horizontal(0);
        let log = gtk::Button::with_label("Open Log");
        log.set_tooltip_text(Some("Open Agent log"));
        log.set_relief(gtk::ReliefStyle::None);
        log.connect_clicked(|_| {
            let uri = gio::File::for_path(state_dir().join("ak820-agent.log")).uri();
            let _ = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE);
        });
        links.pack_start(&log, false, false, 0);
        let help = gtk::LinkButton::with_label("https://github.com/jdlien/ak820-pro#readme", "Help");
        help.set_tooltip_text(Some("Open AK820 Agent help"));
        links.pack_end(&help, false, false, 0);
        body.add(&links);

        let panel = Rc::new(Self {
            window, running, toggle, warning, keyboard, receiver, caps_lock, playing, clock, sync,
            customize, gif_edit, firmware, details, bluetooth, updates, check,
            busy: Cell::new(false), refreshing: Cell::new(false),
            status: RefCell::new(Status::default()), release: RefCell::new(None),
        });
        settings.connect_clicked({
            let panel = Rc::downgrade(&panel);
            move |_| if let Some(panel) = panel.upgrade() { settings::open(&panel); }
        });
        panel.bind();
        panel.window.show_all();
        panel.refresh();
        panel.check_updates();
        let timer = glib::timeout_add_seconds_local(2, {
            let panel = panel.clone();
            move || {
                panel.refresh();
                glib::ControlFlow::Continue
            }
        });
        let timer = Cell::new(Some(timer));
        // The timer owns the panel until the window closes.
        panel.window.connect_destroy(move |_| {
            if let Some(timer) = timer.take() {
                timer.remove();
            }
        });
    }

    fn bind(self: &Rc<Self>) {
        let panel = Rc::downgrade(self);
        self.toggle.connect_state_set(move |toggle, desired| {
            let Some(panel) = panel.upgrade() else { return glib::Propagation::Proceed; };
            if panel.busy.get() || panel.status.borrow().updating() {
                return glib::Propagation::Stop;
            }
            if desired != panel.status.borrow().running {
                panel.host_action(vec![if desired { "install" } else { "uninstall" }.into()], false);
                return glib::Propagation::Stop;
            }
            toggle.set_state(desired);
            glib::Propagation::Proceed
        });
        for (button, args) in [
            (&self.customize, vec!["studio", "gui", "lighting"]),
            (&self.gif_edit, vec!["studio", "gui", "gif"]),
            (&self.sync, vec!["clock", "sync"]),
        ] {
            let panel = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(panel) = panel.upgrade() {
                    panel.host_action(args.iter().map(ToString::to_string).collect(), false);
                }
            });
        }
        let panel = Rc::downgrade(self);
        self.receiver.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() { panel.receiver_dialog(); }
        });
        let panel = Rc::downgrade(self);
        self.caps_lock.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() { panel.caps_lock_dialog(); }
        });
        let panel = Rc::downgrade(self);
        self.details.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() { panel.firmware_dialog(); }
        });
        let panel = Rc::downgrade(self);
        self.check.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() { panel.check_updates(); }
        });
        let panel = Rc::downgrade(self);
        self.window.connect_delete_event(move |_, _| {
            panel.upgrade().filter(|panel| panel.busy.get())
                .map_or(glib::Propagation::Proceed, |_| glib::Propagation::Stop)
        });
    }

    fn show_warning(&self, text: &str) {
        self.warning.set_text(text);
        self.warning.set_visible(!text.is_empty());
    }

    fn refresh(self: &Rc<Self>) {
        if self.busy.get() || self.refreshing.replace(true) {
            return;
        }
        let panel = Rc::downgrade(self);
        background(Status::read, move |status| {
            let Some(panel) = panel.upgrade() else { return; };
            panel.refreshing.set(false);
            *panel.status.borrow_mut() = status;
            panel.paint();
        });
    }

    fn paint(&self) {
        let status = self.status.borrow();
        let ready = !self.busy.get() && !status.updating();
        self.running.set_text(if status.running { "Running at login" } else { "Off" });
        self.toggle.set_state(status.running);
        self.toggle.set_active(status.running);
        self.toggle.set_sensitive(ready);
        self.keyboard.value.set_text(if status.usb { "USB" } else if status.receiver { "2.4 GHz dongle" } else { "Not connected" });
        self.customize.set_sensitive(ready);
        self.gif_edit.set_sensitive(ready);
        self.receiver.set_sensitive(ready);
        self.sync.set_sensitive(ready && status.running && status.usb);
        let track = status.get("media_last_text").trim();
        self.playing.title.set_text(if !status.running || track.is_empty() || track.starts_with("none") {
            "Nothing playing"
        } else {
            track.split_once(' ').map_or(track, |(_, name)| name.trim())
        });
        self.playing.title.set_tooltip_text(Some(track));
        let clock = status.clock();
        self.clock.value.set_text(&clock);
        let token = status.get("health_build_token");
        let firmware = if !status.usb {
            "Connect by USB to check".into()
        } else if status.running && !token.is_empty() {
            format!("Build {}", token.trim_start_matches("0x"))
        } else {
            "Ready".into()
        };
        self.firmware.value.set_text(&firmware);
        self.bluetooth.value.set_text(if status.running && !status.get("lockchan").is_empty() {
            status.get("lockchan")
        } else { "Off" });
    }

    fn host_action(self: &Rc<Self>, args: Vec<String>, maintenance: bool) {
        if self.busy.replace(true) {
            return;
        }
        self.show_warning("");
        self.paint();
        let panel = Rc::downgrade(self);
        background(move || {
            let pause = maintenance && service::active();
            if pause { service::systemctl(&["stop", "ak820-agent.service"])?; }
            let result = cli(&args);
            if pause {
                let resumed = service::systemctl(&["start", "ak820-agent.service"]);
                result.and(resumed.map(|_| String::new()))
            } else {
                result
            }
        }, move |result| {
            if let Some(panel) = panel.upgrade() {
                panel.busy.set(false);
                if let Err(error) = result { panel.show_warning(&error); }
                panel.refresh();
            }
        });
    }

    fn caps_lock_dialog(&self) {
        const PROFILE: &str = "/etc/keyd/ak820-caps-lock.conf";
        let dialog = self.dialog("Linux Caps Lock");
        let content = dialog.content_area();
        content.add(&wrap_label("The AK820 keyd profile sends a complete Caps Lock tap as soon as you press the key. When you turn Caps Lock off, the next letter can be lowercase even while you are still holding Caps Lock."));
        let status = wrap_label("Checking keyd…");
        status.set_selectable(true);
        content.add(&status);
        background(move || {
            let state = command("/usr/bin/systemctl", &["show", "keyd.service", "-p", "ActiveState", "-p", "LoadState"]);
            let service = match state {
                Ok(state) if state.lines().any(|s| s == "LoadState=not-found") => "keyd service is not installed.".into(),
                Ok(state) if state.lines().any(|s| s == "ActiveState=active") => "keyd service is running.".into(),
                Ok(state) => format!("keyd service state: {}", state.lines().find_map(|s| s.strip_prefix("ActiveState=")).unwrap_or("unknown")),
                Err(error) => format!("Could not check keyd: {error}"),
            };
            let profile = match std::fs::read_to_string(PROFILE) {
                Ok(text) => {
                    let mut main = false;
                    let mut binding = None;
                    for line in text.lines().map(str::trim) {
                        if line.starts_with('[') { main = line == "[main]"; }
                        if main {
                            if let Some((key, action)) = line.split_once('=') {
                                if key.trim() == "capslock" { binding = Some(action.trim()); }
                            }
                        }
                    }
                    format!("Profile: {PROFILE}\nCaps Lock binding: {}", binding.unwrap_or("no binding in [main]"))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!(
                    "No profile at {PROFILE}. The USB and 2.4 GHz example is in /usr/share/doc/ak820-agent/examples/ak820-caps-lock.conf."
                ),
                Err(e) => format!("Could not read {PROFILE}: {e}"),
            };
            format!("{service}\n{profile}")
        }, move |text| status.set_text(&text));
        dialog.connect_response(|dialog, _| dialog.close());
        dialog.show_all();
    }

    fn receiver_dialog(self: &Rc<Self>) {
        let dialog = self.dialog("2.4 GHz receiver");
        let content = dialog.content_area();
        let status = wrap_label("Checking receiver…");
        let output = wrap_label("");
        output.set_selectable(true);
        let expanded = gtk::Expander::new(Some("Diagnostic details"));
        expanded.add(&output);
        let controls = horizontal(8);
        let check = gtk::Button::with_label("Check again");
        let enable = gtk::Button::with_label("Enable sleep fix…");
        let disable = gtk::Button::with_label("Disable sleep fix…");
        for button in [&check, &enable, &disable] { controls.add(button); }
        content.add(&status);
        content.add(&wrap_label("The sleep fix keeps Linux polling the receiver when the keyboard switches modes."));
        content.add(&controls);
        content.add(&gtk::LinkButton::with_label(
            "https://github.com/druby-luke/ak820-dongle-linux-fix", "Original sleep fix by Luke (druby-luke)",
        ));
        content.add(&expanded);
        let update = {
            let status = status.clone();
            let buttons = [check.clone(), enable.clone(), disable.clone()];
            Rc::new(move |action: Option<&'static str>| {
                for button in &buttons { button.set_sensitive(false); }
                let buttons = buttons.clone();
                let status = status.clone();
                let output = output.clone();
                background(move || {
                    if let Some(action) = action {
                        if !Path::new("/usr/lib/systemd/system/ak820-receiver@.service").is_file() {
                            return Err("Install the updated AK820 Agent system package to change receiver settings.".into());
                        }
                        if !Path::new("/usr/bin/ak820-dongle-diagnose").is_file() {
                            return Err("Install the companion ak820-dongle-fix package first.".into());
                        }
                        let unit = format!("ak820-receiver@{action}.service");
                        command("/usr/bin/systemctl", &["--system", "start", &unit])?;
                    }
                    command("/usr/bin/ak820-dongle-diagnose", &[])
                }, move |result| {
                    for button in &buttons { button.set_sensitive(true); }
                    match result {
                        Ok(text) => {
                            // The diagnostic also lists the wired keyboard. Count
                            // receiver interfaces only within the accepted section.
                            let mut receiver = false;
                            let mut total = 0;
                            let mut active = 0;
                            for line in text.lines() {
                                if line.starts_with("USB ") { receiver = line.contains(" 0c45:fdfd "); }
                                if line.trim_start().starts_with("target check:") {
                                    receiver &= line.trim() == "target check: match";
                                }
                                if receiver && line.contains("descriptor:") {
                                    total += 1;
                                    active += usize::from(line.contains("keepalive:active"));
                                }
                            }
                            status.set_text(&if total == 0 { "Receiver not connected.".into() }
                                else { format!("Sleep fix active on {active} of {total} receiver interfaces.") });
                            output.set_text(&text);
                        }
                        Err(error) => status.set_text(&error),
                    }
                });
            })
        };
        for (button, action) in [(check, None), (enable, Some("enable")), (disable, Some("disable"))] {
            let update = update.clone();
            button.connect_clicked(move |_| update(action));
        }
        update(None);
        // Return from the button callback before accepting further GTK or
        // accessibility events. A nested dialog loop can stall its caller.
        dialog.connect_response(|dialog, _| dialog.close());
        dialog.show_all();
    }

    fn dialog(&self, title: &str) -> gtk::Dialog {
        let dialog = gtk::Dialog::with_buttons(Some(title), Some(&self.window), gtk::DialogFlags::MODAL,
            &[("Close", gtk::ResponseType::Close)]);
        let content = dialog.content_area();
        content.set_border_width(16);
        content.set_spacing(12);
        dialog
    }
}

fn horizontal(spacing: i32) -> gtk::Box { gtk::Box::new(gtk::Orientation::Horizontal, spacing) }

fn label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label
}

fn wrap_label(text: &str) -> gtk::Label {
    let label = label(text);
    label.set_line_wrap(true);
    label.set_max_width_chars(48);
    label
}

fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    complete: impl FnOnce(T) + 'static,
) {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::spawn(move || { let _ = send.send(work()); });
    let mut complete = Some(complete);
    glib::timeout_add_local(Duration::from_millis(30), move || match receive.try_recv() {
        Ok(value) => { complete.take().unwrap()(value); glib::ControlFlow::Break }
        Err(mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
    });
}

fn cli(args: &[String]) -> Result<String, String> {
    let cli = std::env::current_exe().map_err(|error| error.to_string())?;
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    command(cli, &args)
}

fn command(path: impl AsRef<Path>, args: &[&str]) -> Result<String, String> {
    let path = path.as_ref();
    let output = Command::new(path).args(args).output()
        .map_err(|err| format!("{}: {err}", path.display()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().into())
    } else {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let text = format!("{stdout}{stderr}").trim().to_owned();
        if text.is_empty() { Err(format!("{} exited with {}", path.display(), output.status)) }
        else { Err(text) }
    }
}

const STYLE: &str = "
.agent-group { border-radius: 9px; border: 1px solid alpha(@theme_fg_color, 0.16);
               background-color: alpha(@theme_fg_color, 0.035); }
.agent-row { padding: 9px 12px; }
.agent-muted { color: alpha(@theme_fg_color, 0.66); }
.agent-warning { color: #bf6821; }
.agent-title { font-weight: bold; font-size: 15px; }
.agent-tile { color: white; border-radius: 5px; padding: 4px; }
.agent-blue { background-color: #337ad5; }
.agent-pink { background-color: #c8488b; }
.agent-orange { background-color: #cc802c; }
.agent-purple { background-color: #845db5; }
.agent-green { background-color: #398356; }
.agent-gray { background-color: #73777e; }
";
