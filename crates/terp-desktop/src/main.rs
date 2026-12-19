//! Terp: manage a repeater over USB.

use std::sync::mpsc::{Receiver, Sender};

use eframe::egui;
use terp_desktop::settings::{Check, FIELDS, Kind, Level, set_command};
use terp_desktop::worker::{self, Ask, Event};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820.0, 620.0])
            .with_title("Terp"),
        ..Default::default()
    };
    eframe::run_native(
        "Terp",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

#[derive(PartialEq)]
enum Tab {
    Overview,
    Settings,
    Console,
}

struct App {
    ask: Sender<Ask>,
    events: Receiver<Event>,
    ports: Vec<String>,
    port: String,
    /// The connected port, if any.
    connected: Option<String>,
    /// Waiting for an answer: buttons that send stay off.
    busy: bool,
    message: Option<String>,
    tab: Tab,
    version: String,
    public_key: String,
    status: String,
    checks: Vec<Check>,
    /// What the repeater has, per field.
    values: Vec<Option<String>>,
    /// What the owner typed, per field.
    edits: Vec<String>,
    typed: String,
    log: Vec<(String, String)>,
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        let ctx = ctx.clone();
        let (ask, events) = worker::start(move || ctx.request_repaint());
        let ports = worker::ports();
        Self {
            ask,
            events,
            port: ports.first().cloned().unwrap_or_default(),
            ports,
            connected: None,
            busy: false,
            message: None,
            tab: Tab::Overview,
            version: String::new(),
            public_key: String::new(),
            status: String::new(),
            checks: Vec::new(),
            values: vec![None; FIELDS.len()],
            edits: vec![String::new(); FIELDS.len()],
            typed: String::new(),
            log: Vec::new(),
        }
    }

    fn send(&mut self, ask: Ask) {
        self.busy = !matches!(ask, Ask::Disconnect);
        self.message = None;
        let _ = self.ask.send(ask);
    }

    fn hear(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Connected(port) => self.connected = Some(port),
                Event::Disconnected(why) => {
                    self.connected = None;
                    self.busy = false;
                    self.message = why;
                }
                Event::Overview {
                    version,
                    public_key,
                    status,
                    checks,
                } => {
                    (self.version, self.public_key, self.status, self.checks) =
                        (version, public_key, status, checks);
                }
                Event::Values(values) => {
                    self.edits = values
                        .iter()
                        .map(|v| v.clone().unwrap_or_default())
                        .collect();
                    self.values = values;
                    self.busy = false;
                }
                Event::Answer { command, text } => {
                    if self.tab != Tab::Console && !text.starts_with("OK") {
                        self.message = Some(format!("{command}: {text}"));
                    }
                    self.log.push((command, text));
                    // A change is followed by its values; a typed command is done here.
                    if self.tab == Tab::Console {
                        self.busy = false;
                    }
                }
            }
        }
    }

    fn connection(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(port) = self.connected.clone() {
                ui.label(format!("Connected to {port}"));
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Read again"))
                    .clicked()
                {
                    self.send(Ask::Refresh);
                }
                if ui.button("Disconnect").clicked() {
                    self.send(Ask::Disconnect);
                }
            } else {
                egui::ComboBox::from_label("USB port")
                    .selected_text(if self.port.is_empty() {
                        "none found"
                    } else {
                        &self.port
                    })
                    .show_ui(ui, |ui| {
                        for port in &self.ports {
                            ui.selectable_value(&mut self.port, port.clone(), port);
                        }
                    });
                if ui.button("Look again").clicked() {
                    self.ports = worker::ports();
                    if !self.ports.contains(&self.port) {
                        self.port = self.ports.first().cloned().unwrap_or_default();
                    }
                }
                let can = !self.busy && !self.port.is_empty();
                if ui.add_enabled(can, egui::Button::new("Connect")).clicked() {
                    self.send(Ask::Connect(self.port.clone()));
                }
            }
            if self.busy {
                ui.spinner();
            }
        });
        if let Some(message) = &self.message {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
    }

    fn overview(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("about")
            .num_columns(2)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                ui.label("Firmware");
                ui.label(&self.version);
                ui.end_row();
                ui.label("Public key");
                ui.monospace(&self.public_key);
                ui.end_row();
            });
        ui.separator();
        ui.heading("Self-test");
        egui::Grid::new("checks")
            .num_columns(3)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                for check in &self.checks {
                    let (word, color) = match check.level {
                        Level::Ok => ("OK", egui::Color32::from_rgb(0x2e, 0x7d, 0x32)),
                        Level::Warn => ("Warning", ui.visuals().warn_fg_color),
                        Level::Fail => ("Failed", ui.visuals().error_fg_color),
                    };
                    ui.label(&check.part);
                    ui.colored_label(color, word);
                    ui.label(&check.detail);
                    ui.end_row();
                }
            });
        ui.separator();
        ui.heading("Status");
        ui.monospace(&self.status);
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.label(
            "Changes apply when you press Save. Some, such as the radio, apply after a reboot.",
        );
        egui::Grid::new("settings")
            .num_columns(3)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                for (i, field) in FIELDS.iter().enumerate() {
                    ui.label(field.label);
                    let Some(current) = self.values[i].clone() else {
                        ui.weak("not on this firmware");
                        ui.end_row();
                        continue;
                    };
                    match field.kind {
                        Kind::Text => {
                            ui.text_edit_singleline(&mut self.edits[i]);
                        }
                        Kind::Choice(choices) => {
                            egui::ComboBox::from_id_salt(field.key)
                                .selected_text(self.edits[i].clone())
                                .show_ui(ui, |ui| {
                                    for &choice in choices {
                                        ui.selectable_value(
                                            &mut self.edits[i],
                                            choice.to_owned(),
                                            choice,
                                        );
                                    }
                                });
                        }
                    }
                    let changed = self.edits[i].trim() != current;
                    if ui
                        .add_enabled(changed && !self.busy, egui::Button::new("Save"))
                        .clicked()
                    {
                        match set_command(field, &self.edits[i]) {
                            Ok(command) => self.send(Ask::Change(command)),
                            Err(why) => self.message = Some(format!("{}: {why}", field.label)),
                        }
                    }
                    ui.end_row();
                }
            });
    }

    fn console(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.typed).hint_text("a command, such as status"),
            );
            let go = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui
                .add_enabled(!self.busy, egui::Button::new("Send"))
                .clicked()
                || go)
                && !self.busy
            {
                let command = std::mem::take(&mut self.typed);
                if !command.trim().is_empty() {
                    self.send(Ask::Command(command.trim().to_owned()));
                }
                field.request_focus();
            }
        });
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for (command, text) in &self.log {
                    ui.strong(format!("> {command}"));
                    ui.monospace(text);
                }
            });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.hear();
        egui::Panel::top("connection").show(ui, |ui| {
            ui.add_space(6.0);
            self.connection(ui);
            ui.add_space(4.0);
            if self.connected.is_some() {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::Overview, "Overview");
                    ui.selectable_value(&mut self.tab, Tab::Settings, "Settings");
                    ui.selectable_value(&mut self.tab, Tab::Console, "Console");
                });
            }
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if self.connected.is_none() {
                ui.label("Connect a repeater with a USB cable, pick its port and press Connect.");
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                Tab::Overview => self.overview(ui),
                Tab::Settings => self.settings(ui),
                Tab::Console => self.console(ui),
            });
        });
    }
}
