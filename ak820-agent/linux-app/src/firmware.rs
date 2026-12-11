use super::*;
use crate::firmware::{agent, feed, txn};
use std::fs;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const RELEASES: &str = "https://github.com/jdlien/ak820-pro/releases";
const FEED_FILE: &str = "firmware-release.json";

#[derive(Clone)]
pub(super) struct SignedRelease {
    feed: String,
    signature: String,
    release: feed::Release,
}

fn download(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let output = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https",
            "--proto-redir", "=https", "--max-time", "30", "--max-filesize", &max.to_string(), url])
        .output().map_err(|err| format!("curl: {err}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    if output.stdout.len() > max {
        return Err("The firmware download exceeded the size limit.".into());
    }
    Ok(output.stdout)
}

impl SignedRelease {
    fn fetch() -> Result<Self, String> {
        let url = format!("{RELEASES}/latest/download/{FEED_FILE}");
        let bytes = download(&url, 2_000_000)?;
        let signature = String::from_utf8(download(&format!("{url}.sig"), 4096)?)
            .map_err(|err| err.to_string())?;
        let release = feed::open(&bytes, signature.trim(), &feed::UPDATE_KEY)?;
        let feed = String::from_utf8(bytes).map_err(|err| err.to_string())?;
        Ok(Self { feed, signature, release })
    }

    fn submit(&self, flavor: &str, unknown: bool, pending: &Mutex<Submission>) -> Result<String, String> {
        let identification: serde_json::Value = serde_json::from_str(&cli(&[
            "firmware".into(), "identify".into(),
        ])?).map_err(|err| err.to_string())?;
        let token = identification["source_token"].as_str().ok_or("The firmware build was not identified.")?;
        let token_number = u32::from_str_radix(token.trim_start_matches("0x"), 16).map_err(|err| err.to_string())?;
        let location = identification["location"].as_str().ok_or("The USB port was not identified.")?;
        let build = feed::select(&self.release, &feed::identify(&self.release, token_number), flavor, unknown)?;
        let image = download(&format!("{RELEASES}/download/{}/{}", self.release.tag, build.file), feed::MAX_IMAGE)?;
        feed::check_image(&image, build)?;
        let id = format!("linux-{}", glib::uuid_string_random());
        let staging = state_dir().join("firmware-staged").join(&id);
        fs::create_dir_all(&staging).map_err(|err| err.to_string())?;
        let image_path = staging.join("firmware.bin");
        let inbox = agent::inbox();
        fs::create_dir_all(&inbox).map_err(|err| err.to_string())?;
        let expires = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|err| err.to_string())?.as_secs() + 600;
        let req = serde_json::json!({
            "id": id, "source_token": token, "location": location,
            "tag": self.release.tag, "flavor": flavor,
            "unknown_confirmed": unknown, "macros_dropped_ok": false,
            "expires": expires, "image": image_path, "feed": self.feed, "feed_sig": self.signature.trim(),
        });
        let mut slot = pending.lock().unwrap();
        if matches!(*slot, Submission::Cancelled) {
            let _ = fs::remove_dir(&staging);
            return Err("Update cancelled before submission.".into());
        }
        save(&image_path, &image)?;
        txn::sync_dir(&staging)?;
        let temporary = inbox.join(format!(".{id}.tmp"));
        let final_path = inbox.join(format!("{id}.json"));
        save(&temporary, req.to_string().as_bytes())?;
        fs::rename(&temporary, &final_path).map_err(|err| err.to_string())?;
        *slot = Submission::Published(id.clone());
        txn::sync_dir(&inbox)?;
        Ok(id)
    }
}

fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::OpenOptions::new().create_new(true).write(true).open(path)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        }).map_err(|err| format!("{}: {err}", path.display()))
}

#[derive(Default)]
enum Submission {
    #[default]
    Ready,
    Downloading,
    Cancelled,
    Published(String),
}

impl Panel {
    pub(super) fn check_updates(self: &Rc<Self>) {
        self.check.set_sensitive(false);
        self.updates.value.set_text("Checking…");
        let panel = Rc::downgrade(self);
        background(SignedRelease::fetch, move |result| {
            let Some(panel) = panel.upgrade() else { return; };
            panel.check.set_sensitive(true);
            match result {
                Ok(release) => {
                    panel.updates.value.set_tooltip_text(None);
                    panel.updates.value.set_text(&format!("Firmware {}", release.release.tag));
                    *panel.release.borrow_mut() = Some(release);
                }
                Err(error) => {
                    panel.updates.value.set_text("Check failed");
                    panel.updates.value.set_tooltip_text(Some(&error));
                }
            }
        });
    }

    pub(super) fn firmware_dialog(self: &Rc<Self>) {
        let dialog = self.dialog("Firmware");
        let content = dialog.content_area();
        content.add(&label("Keyboard settings and firmware"));
        for (title, action) in [
            ("Back up keyboard settings…", "backup"),
            ("Restore keyboard settings…", "restore"),
        ] {
            let button = gtk::Button::with_label(title);
            let panel = Rc::downgrade(self);
            let parent = dialog.clone();
            button.connect_clicked(move |_| {
                let Some(panel) = panel.upgrade() else { return; };
                let picker = gtk::FileChooserDialog::with_buttons(
                    Some(if action == "backup" { "Choose a folder for backups" } else { "Choose a keyboard backup" }),
                    Some(&parent), gtk::FileChooserAction::SelectFolder,
                    &[("Cancel", gtk::ResponseType::Cancel), ("Choose", gtk::ResponseType::Ok)],
                );
                if picker.run() == gtk::ResponseType::Ok {
                    if let Some(mut path) = picker.filename() {
                        if action == "backup" {
                            let time = glib::DateTime::now_local().ok()
                                .and_then(|date| date.format("%Y%m%d-%H%M%S").ok());
                            path.push(format!("ak820-backup-{}", time.as_deref().unwrap_or("keyboard")));
                        }
                        panel.host_action(vec!["firmware".into(), action.into(), path.to_string_lossy().into_owned()], true);
                    }
                }
                picker.close();
            });
            content.add(&button);
        }
        let update = gtk::Button::with_label("Update firmware…");
        let panel = Rc::downgrade(self);
        update.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() { panel.update_dialog(); }
        });
        content.add(&update);
        let resume = gtk::Button::with_label("Finish interrupted update…");
        let panel = Rc::downgrade(self);
        resume.connect_clicked(move |_| {
            if let Some(panel) = panel.upgrade() {
                panel.host_action(vec!["firmware".into(), "resume".into()], true);
            }
        });
        content.add(&resume);
        dialog.show_all();
        dialog.run();
        dialog.close();
    }

    fn update_dialog(self: &Rc<Self>) {
        let release = self.release.borrow().clone();
        let Some(release) = release else {
            self.check_updates();
            self.show_warning("Open Firmware again after the Updates row finishes checking.");
            return;
        };
        let dialog = self.dialog("Firmware Update");
        let body = dialog.content_area();
        body.add(&label(&format!("Update the keyboard to {}", release.release.tag)));
        body.add(&wrap_label("The Agent backs up and restores keyboard settings. Keep its USB cable connected."));
        let standard = gtk::RadioButton::with_label("Standard screen");
        let alternate = gtk::RadioButton::with_label_from_widget(&standard, "Alternate screen (fpb)");
        let token = self.status.borrow().get("health_build_token").to_owned();
        let is_alternate = matches!(token.as_str(), "0x2cb5521c" | "0x907f8d9c")
            || release.release.history.iter().any(|entry| entry.token == token && entry.flavor == "fpb");
        alternate.set_active(is_alternate);
        let confirm = gtk::CheckButton::with_label("Use this screen type for an unrecognized build");
        let detail = wrap_label("");
        let progress = gtk::ProgressBar::new();
        let update = gtk::Button::with_label("Update keyboard");
        let cancel = gtk::Button::with_label("Cancel");
        for widget in [
            standard.upcast_ref::<gtk::Widget>(), alternate.upcast_ref(), confirm.upcast_ref(),
            detail.upcast_ref(), progress.upcast_ref(), update.upcast_ref(), cancel.upcast_ref(),
        ] { body.add(widget); }
        let pending = Arc::new(Mutex::new(Submission::Ready));
        update.connect_clicked({
            let panel = Rc::downgrade(self);
            let pending = pending.clone();
            let detail = detail.clone();
            let buttons = [standard.clone().upcast::<gtk::Widget>(), alternate.clone().upcast(),
                confirm.clone().upcast(), update.clone().upcast()];
            move |_| {
                let Some(panel) = panel.upgrade() else { return; };
                if !panel.status.borrow().running {
                    detail.set_text("Switch the Agent on in the main window first.");
                    return;
                }
                let flavor = if alternate.is_active() { "fpb" } else { "daily" };
                let unknown = confirm.is_active();
                for button in &buttons { button.set_sensitive(false); }
                *pending.lock().unwrap() = Submission::Downloading;
                detail.set_text("Downloading and verifying firmware…");
                let work = pending.clone();
                let pending = pending.clone();
                let release = release.clone();
                let detail = detail.clone();
                let buttons = buttons.clone();
                background(move || release.submit(flavor, unknown, &work), move |result| match result {
                    Ok(_) => detail.set_text("Starting…"),
                    Err(error) => {
                        detail.set_text(&error);
                        let mut state = pending.lock().unwrap();
                        if matches!(*state, Submission::Downloading) {
                            *state = Submission::Ready;
                            for button in &buttons { button.set_sensitive(true); }
                        }
                    }
                });
            }
        });
        cancel.connect_clicked({
            let pending = pending.clone();
            let detail = detail.clone();
            move |_| {
                let mut state = pending.lock().unwrap();
                if let Submission::Published(id) = &*state {
                    let id = id.clone();
                    let detail = detail.clone();
                    background(move || cli(&["firmware".into(), "cancel".into(), id]), move |result| {
                        detail.set_text(&result.unwrap_or_else(|error| error));
                    });
                } else {
                    *state = Submission::Cancelled;
                    detail.set_text("Update cancelled.");
                }
            }
        });
        let timer = glib::timeout_add_local(Duration::from_millis(500), {
            let panel = Rc::downgrade(self);
            let pending = pending.clone();
            move || {
                if let Some(panel) = panel.upgrade() {
                    if let Submission::Published(id) = &*pending.lock().unwrap() {
                        let status = panel.status.borrow();
                        let refused = agent::inbox().join(format!("{id}.refused"));
                        if let Ok(reason) = fs::read_to_string(refused) {
                            detail.set_text(&reason.chars().take(2000).collect::<String>());
                        } else if status.get("firmware_id") == id {
                            let text = status.get("firmware_progress");
                            detail.set_text(if text.is_empty() { status.get("firmware_phase") } else { text });
                            if status.get("firmware_phase") == "done" {
                                progress.set_fraction(1.0);
                                cancel.set_sensitive(false);
                            } else if status.updating() {
                                progress.pulse();
                            }
                        }
                    }
                }
                glib::ControlFlow::Continue
            }
        });
        dialog.show_all();
        dialog.run();
        {
            let mut state = pending.lock().unwrap();
            if matches!(*state, Submission::Downloading) { *state = Submission::Cancelled; }
        }
        timer.remove();
        dialog.close();
    }
}
