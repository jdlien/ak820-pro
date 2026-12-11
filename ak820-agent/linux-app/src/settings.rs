//! GTK presentation of the same live descriptions and queued changes as the upstream Agent.
use super::{
    background, horizontal, label,
    state_dir, wrap_label, Panel,
};
use crate::settings_model::{keyboard_name, Effect, Model, State};
use gtk::prelude::*;
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

struct Window {
    dialog: gtk::Dialog,
    fields: gtk::Box,
    notice: gtk::Label,
    model: RefCell<Model>,
    drawn: RefCell<Option<State>>,
    closing: Cell<bool>,
}

pub(super) fn open(panel: &Panel) {
    let dialog = panel.dialog("Keyboard Settings");
    dialog.set_default_size(550, 560);
    let notice = wrap_label("");
    dialog.content_area().add(&notice);
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_vexpand(true);
    let fields = gtk::Box::new(gtk::Orientation::Vertical, 8);
    fields.set_border_width(6);
    scroll.add(&fields);
    dialog.content_area().pack_start(&scroll, true, true, 0);
    let w = Rc::new(Window {
        dialog,
        fields,
        notice,
        model: Default::default(),
        drawn: Default::default(),
        closing: Cell::new(false),
    });
    let weak = Rc::downgrade(&w);
    w.dialog.connect_response(move |_, _| {
        if let Some(w) = weak.upgrade() {
            w.close();
        }
    });
    let weak = Rc::downgrade(&w);
    w.dialog.connect_delete_event(move |_, _| {
        if let Some(w) = weak.upgrade() {
            w.close();
        }
        glib::Propagation::Stop
    });
    w.model.borrow_mut().start();
    w.dialog.show_all();
    w.render();
    w.pump();
    glib::timeout_add_local(Duration::from_secs(1), move || {
        if !w.dialog.is_visible() {
            return glib::ControlFlow::Break;
        }
        if w.closing.get() {
            return glib::ControlFlow::Continue;
        }
        if w.dialog.is_active() {
            w.model.borrow_mut().poll();
            w.pump();
        }
        glib::ControlFlow::Continue
    });
}

impl Window {
    fn close(self: &Rc<Self>) {
        if self.closing.replace(true) {
            return;
        }
        self.model.borrow_mut().stop();
        self.dialog.set_sensitive(false);
        self.pump();
    }

    fn pump(self: &Rc<Self>) {
        let req = self.model.borrow_mut().next_request();
        let Some(req) = req else {
            if self.closing.get() && !self.model.borrow().busy() {
                self.dialog.hide();
            }
            return;
        };
        let w = self.clone();
        background(
            move || crate::settings::ask(&state_dir().join("settings.sock"), &req),
            move |answer| {
                let result = w.model.borrow_mut().done(answer);
                if let Some(Effect::SaveFailed(error)) = result {
                    w.closing.set(false);
                    w.dialog.set_sensitive(true);
                    w.model.borrow_mut().last_error = Some(error);
                }
                if !w.closing.get() {
                    w.render();
                }
                w.pump();
            },
        );
    }

    fn render(self: &Rc<Self>) {
        let model = self.model.borrow();
        let state = model.state().clone();
        self.notice.set_text(model.last_error.as_deref().unwrap_or_else(|| match &state {
            State::Loaded(d) if d["editable"] == false => "This firmware supports viewing settings. Editing requires keyboard settings firmware v0.7 or later.",
            State::Unavailable(reason) => reason,
            State::Loading => "Reading keyboard settings…",
            _ => "",
        }));
        self.notice.set_visible(!self.notice.text().is_empty());
        if model.dragging || model.busy() || self.drawn.borrow().as_ref() == Some(&state) {
            return;
        }
        drop(model);
        *self.drawn.borrow_mut() = Some(state.clone());
        for child in self.fields.children() {
            self.fields.remove(&child);
        }
        match state {
            State::Loading => (),
            State::Unavailable(_) => self.action(&self.fields, "Try again", |w| {
                w.model.borrow_mut().retry();
                w.pump();
            }),
            State::Loaded(data) => {
                let editable = data["editable"] == true;
                for section in data["sections"].as_array().into_iter().flatten() {
                    let title = section["title"].as_str().unwrap_or("");
                    let heading = label(title);
                    heading.style_context().add_class("agent-title");
                    self.fields.add(&heading);
                    for field in section["fields"].as_array().into_iter().flatten() {
                        self.field(field, editable, data["profile_writes"] == true);
                    }
                    if title.starts_with("Profiles")
                        && data["profile_writes"] == true
                        && section["full"] != true
                    {
                        self.action(&self.fields, "Save as new profile", |w| {
                            w.profile_prompt("save", None, None, "")
                        });
                    }
                }
            }
        }
        self.fields.show_all();
    }

    fn action(self: &Rc<Self>, row: &gtk::Box, name: &str, run: impl Fn(&Rc<Self>) + 'static) {
        let button = gtk::Button::with_label(name);
        button.set_tooltip_text(Some(name));
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                run(&w);
            }
        });
        row.add(&button);
    }

    fn field(self: &Rc<Self>, field: &Value, editable: bool, write_profiles: bool) {
        let key = field["key"].as_str().unwrap_or("").to_owned();
        let name = field["name"].as_str().unwrap_or("");
        let raw = self
            .model
            .borrow()
            .shown(&key)
            .unwrap_or_else(|| field["raw"].as_u64().unwrap_or(0) as u8);
        let row = horizontal(6);
        let title = label(name);
        title.set_tooltip_text(field["explain"].as_str());
        row.pack_start(&title, true, true, 0);
        self.fields.add(&row);
        let weak = Rc::downgrade(self);
        match field["kind"].as_str().unwrap_or("") {
            "choice" => {
                let combo = gtk::ComboBoxText::new();
                for item in field["choices"].as_array().into_iter().flatten() {
                    combo.append(
                        Some(&item["value"].to_string()),
                        item["label"].as_str().unwrap_or(""),
                    );
                }
                if !combo.set_active_id(Some(&raw.to_string())) {
                    combo.append(
                        Some(&raw.to_string()),
                        field["display"].as_str().unwrap_or("Unknown"),
                    );
                    combo.set_active_id(Some(&raw.to_string()));
                }
                combo.connect_changed(move |c| {
                    if let (Some(w), Some(v)) =
                        (weak.upgrade(), c.active_id().and_then(|id| id.parse().ok()))
                    {
                        w.model.borrow_mut().set(&key, v);
                        w.pump();
                    }
                });
                row.add(&combo);
            }
            "toggle" => {
                let toggle = gtk::Switch::new();
                toggle.set_active(raw != 0);
                toggle.connect_active_notify(move |s| {
                    if let Some(w) = weak.upgrade() {
                        w.model.borrow_mut().set(&key, i64::from(s.is_active()));
                        w.pump();
                    }
                });
                row.add(&toggle);
            }
            "action" => self.action(&row, "Reset settings", |w| {
                w.profile_prompt("reset", None, None, "")
            }),
            "profile" => {
                let detail = match (field["active"] == true, field["modified"] == true) {
                    (true, true) => "Active · modified",
                    (true, false) => "Active",
                    _ => "",
                };
                row.add(&label(detail));
                if let Some(other) = field["other_side"].as_str() {
                    row.add(&label(other));
                }
                self.action(&row, "Load", move |w| {
                    w.model.borrow_mut().load(raw);
                    w.pump();
                });
                if write_profiles {
                    let actions = horizontal(4);
                    self.fields.add(&actions);
                    for (op, title) in [
                        ("save", "Replace"),
                        ("rename", "Rename"),
                        ("delete", "Delete"),
                    ] {
                        let name = name.to_owned();
                        let crc = field["crc"].as_u64();
                        self.action(&actions, title, move |w| {
                            w.profile_prompt(op, Some(raw), crc, &name)
                        });
                    }
                }
            }
            kind @ ("level" | "percent" | "hue" | "hue-offset") => {
                let max = if kind == "level" { 100. } else { 255. };
                let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., max, 1.);
                scale.set_digits(0);
                scale.set_value_pos(gtk::PositionType::Right);
                scale.set_size_request(190, -1);
                scale.set_value(f64::from(raw));
                let format = kind.to_owned();
                scale.connect_format_value(move |_, v| match format.as_str() {
                    "hue" => format!("{}°", v as u32 * 360 / 256),
                    "hue-offset" => format!("+{}°", v as u32 * 360 / 256),
                    "percent" => format!("{}%", (v as u32 * 100 + 127) / 255),
                    _ => format!("{}%", v as u32),
                });
                let weak_press = weak.clone();
                scale.connect_button_press_event(move |_, _| {
                    if let Some(w) = weak_press.upgrade() {
                        w.model.borrow_mut().dragging = true;
                    }
                    glib::Propagation::Proceed
                });
                let weak_release = weak.clone();
                scale.connect_button_release_event(move |_, _| {
                    if let Some(w) = weak_release.upgrade() {
                        w.model.borrow_mut().dragging = false;
                    }
                    glib::Propagation::Proceed
                });
                scale.connect_value_changed(move |s| {
                    if let Some(w) = weak.upgrade() {
                        w.model.borrow_mut().set(&key, s.value().round() as i64);
                        w.pump();
                    }
                });
                row.add(&scale);
            }
            _ => row.add(&label(field["display"].as_str().unwrap_or(""))),
        }
        row.set_sensitive(editable);
        if let Some(text) = field["explain"].as_str().filter(|t| !t.is_empty()) {
            let hint = wrap_label(&text.replace("**", ""));
            hint.style_context().add_class("agent-muted");
            self.fields.add(&hint);
        }
    }

    fn profile_prompt(
        self: &Rc<Self>,
        op: &'static str,
        slot: Option<u8>,
        crc: Option<u64>,
        name: &str,
    ) {
        let title = match (op, slot) {
            ("save", None) => "Save as new profile",
            ("save", _) => "Replace saved profile",
            ("rename", _) => "Rename profile",
            ("delete", _) => "Delete saved profile",
            _ => "Reset keyboard settings",
        };
        let d = gtk::Dialog::with_buttons(
            Some(title),
            Some(&self.dialog),
            gtk::DialogFlags::MODAL,
            &[
                ("Cancel", gtk::ResponseType::Cancel),
                (title, gtk::ResponseType::Accept),
            ],
        );
        let entry = gtk::Entry::new();
        let naming = op == "rename" || (op == "save" && slot.is_none());
        let area = d.content_area();
        area.set_border_width(12);
        if naming {
            area.add(&label("Profile name (up to 12 printable ASCII characters)"));
            entry.set_max_length(12);
            entry.set_text(name);
            area.add(&entry);
        } else if op == "reset" {
            area.add(&wrap_label(
                "Restore default settings? Saved profiles and screen orientation are kept.",
            ));
        } else {
            area.add(&wrap_label(&format!("{title} “{name}”?")));
        }
        let side = self.model.borrow().side();
        let weak = Rc::downgrade(self);
        d.connect_response(move |d, response| {
            if response == gtk::ResponseType::Accept {
                if let Some(w) = weak.upgrade() {
                    let name = keyboard_name(&entry.text());
                    w.model.borrow_mut().profile(
                        op,
                        slot,
                        naming.then_some(name.as_str()),
                        crc,
                        side,
                    );
                    w.pump();
                }
            }
            d.close();
        });
        d.show_all();
    }
}
