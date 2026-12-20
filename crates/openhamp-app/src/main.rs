#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod store;
mod widgets;

use eframe::egui::{self, Color32, RichText};
use openhamp_audio::{list_devices, Backend, DeviceInfo, Running};
use openhamp_dsp::engine::NamAmp;
use openhamp_dsp::tuner::{Pitch, Tuner};
use openhamp_dsp::*;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use store::{Preset, Settings};
use widgets::*;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OpenHamp")
            .with_inner_size([1180.0, 820.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native("OpenHamp", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// Résultat d'un chargement fait hors du thread de l'interface.
enum Loaded {
    Nam { path: PathBuf, generation: u64, result: Result<(NamAmp, Option<bool>), String> },
    Ir { path: PathBuf, generation: u64, result: Result<Vec<f32>, String> },
}

struct Audio {
    run: Running,
    handle: Handle,
}

struct App {
    settings: Settings,
    saved: Settings,
    last_save: Instant,
    audio: Option<Audio>,
    /// Change à chaque démarrage du son : les chargements d'avant sont ignorés.
    generation: u64,
    sent: Option<Params>,
    error: Option<String>,
    notice: Option<String>,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    nam_status: String,
    nam_has_cab: bool,
    ir_status: String,
    loading: u32,
    devices: Vec<DeviceInfo>,
    devices_for: Option<Backend>,
    show_audio: bool,
    meters: (f32, f32),
    tuner: Tuner,
    pitch: Option<Pitch>,
    tuner_frame: u32,
    presets: Vec<String>,
    new_name: String,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let settings = store::load_settings();
        let (tx, rx) = channel();
        let mut app = Self {
            saved: settings.clone(),
            last_save: Instant::now(),
            audio: None,
            generation: 0,
            sent: None,
            error: None,
            notice: None,
            tx,
            rx,
            nam_status: "Aucune capture".into(),
            nam_has_cab: false,
            ir_status: "Baffle intégré".into(),
            loading: 0,
            devices: vec![],
            devices_for: None,
            show_audio: false,
            meters: (0.0, 0.0),
            tuner: Tuner::new(48000.0),
            pitch: None,
            tuner_frame: 0,
            presets: store::list_presets(),
            new_name: settings.preset_name.clone(),
            settings,
        };
        if app.settings.autostart && !app.settings.audio.input.is_empty() {
            app.start_audio();
        } else {
            app.show_audio = true;
        }
        app
    }

    fn start_audio(&mut self) {
        self.stop_audio();
        match openhamp_audio::start(&self.settings.audio, self.settings.current.params) {
            Ok((run, handle)) => {
                self.generation += 1;
                self.tuner = Tuner::new(run.sample_rate as f32);
                if run.buffer_forced {
                    self.notice = Some(format!(
                        "Le pilote impose un bloc de {} échantillons. Pour le changer, utilise le panneau de contrôle Focusrite.",
                        run.buffer
                    ));
                }
                self.audio = Some(Audio { run, handle });
                self.sent = Some(self.settings.current.params);
                self.error = None;
                self.settings.autostart = true;
                self.reload_files();
            }
            Err(e) => {
                self.error = Some(e);
                self.settings.autostart = false;
            }
        }
    }

    fn stop_audio(&mut self) {
        if let Some(mut a) = self.audio.take() {
            drop(a.run);
            a.handle.collect();
        }
    }

    fn sample_rate(&self) -> Option<f32> {
        self.audio.as_ref().map(|a| a.run.sample_rate as f32)
    }

    /// Recharge capture et IR à la fréquence du flux en cours.
    fn reload_files(&mut self) {
        match self.settings.current.nam.clone() {
            Some(p) => self.load_nam(p),
            None => {
                self.nam_status = "Aucune capture".into();
                self.nam_has_cab = false;
            }
        }
        match self.settings.current.ir.clone() {
            Some(p) => self.load_ir(p),
            None => self.ir_status = "Baffle intégré".into(),
        }
    }

    fn load_nam(&mut self, path: PathBuf) {
        self.settings.current.nam = Some(path.clone());
        let Some(rate) = self.sample_rate() else {
            self.nam_status = format!("{} (chargée au démarrage du son)", file_name(&path));
            return;
        };
        self.nam_status = format!("Chargement de {}…", file_name(&path));
        self.loading += 1;
        let (tx, generation) = (self.tx.clone(), self.generation);
        std::thread::spawn(move || {
            let result = (|| {
                let file = NamModel::from_file(&path).map_err(|e| format!("Capture illisible : {e}"))?;
                let model = Model::from_nam(&file).map_err(|e| format!("Capture non prise en charge : {e}"))?;
                let want = model.expected_sample_rate();
                if (want - rate as f64).abs() > 1.0 {
                    return Err(format!(
                        "Cette capture a été faite à {} Hz mais la carte son tourne à {} Hz. Change la fréquence dans les réglages audio.",
                        want, rate
                    ));
                }
                Ok((NamAmp::new(model), file.includes_cab()))
            })();
            let _ = tx.send(Loaded::Nam { path, generation, result });
        });
    }

    fn load_ir(&mut self, path: PathBuf) {
        self.settings.current.ir = Some(path.clone());
        let Some(rate) = self.sample_rate() else {
            self.ir_status = format!("{} (chargée au démarrage du son)", file_name(&path));
            return;
        };
        self.ir_status = format!("Chargement de {}…", file_name(&path));
        self.loading += 1;
        let (tx, generation) = (self.tx.clone(), self.generation);
        std::thread::spawn(move || {
            let result = ir::load_wav(&path, rate);
            let _ = tx.send(Loaded::Ir { path, generation, result });
        });
    }

    fn receive_loads(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            self.loading = self.loading.saturating_sub(1);
            match msg {
                Loaded::Nam { path, generation, result } => {
                    if generation != self.generation || self.settings.current.nam.as_ref() != Some(&path) {
                        continue;
                    }
                    match result {
                        Ok((amp, cab)) => {
                            if let Some(a) = &mut self.audio {
                                a.handle.load_nam(Some(amp));
                            }
                            self.nam_status = file_name(&path);
                            self.nam_has_cab = cab == Some(true);
                            self.settings.current.params.amp.source = AmpSource::Nam;
                            if self.nam_has_cab && self.settings.current.params.cab.on {
                                self.notice = Some(
                                    "Cette capture contient déjà un baffle. Éteins le bloc Baffle pour éviter un son étouffé.".into(),
                                );
                            }
                        }
                        Err(e) => {
                            self.nam_status = "Aucune capture".into();
                            self.settings.current.nam = None;
                            self.error = Some(e);
                        }
                    }
                }
                Loaded::Ir { path, generation, result } => {
                    if generation != self.generation || self.settings.current.ir.as_ref() != Some(&path) {
                        continue;
                    }
                    match result {
                        Ok(ir) => {
                            if let Some(a) = &mut self.audio {
                                a.handle.load_ir(Some(&ir));
                            }
                            self.ir_status = file_name(&path);
                        }
                        Err(e) => {
                            self.ir_status = "Baffle intégré".into();
                            self.settings.current.ir = None;
                            self.error = Some(e);
                        }
                    }
                }
            }
        }
    }

    /// Applique un preset complet : réglages et fichiers.
    fn apply_preset(&mut self, name: &str, p: Preset) {
        let nam_changed = p.nam != self.settings.current.nam;
        let ir_changed = p.ir != self.settings.current.ir;
        self.settings.current = p;
        self.settings.preset_name = name.to_string();
        self.new_name = name.to_string();
        if let Some(a) = &mut self.audio {
            if nam_changed && self.settings.current.nam.is_none() {
                a.handle.load_nam(None);
            }
            if ir_changed && self.settings.current.ir.is_none() {
                a.handle.load_ir(None);
            }
        }
        if nam_changed || ir_changed {
            self.reload_files();
        }
    }

    /// Travail de chaque image : envoi des réglages, mesures, accordeur, sauvegarde.
    fn tick(&mut self) {
        self.receive_loads();
        let params = self.settings.current.params;
        if let Some(a) = &mut self.audio {
            a.handle.collect();
            if self.sent != Some(params) && a.handle.set_params(params) {
                self.sent = Some(params);
            }
            let (i, o) = a.handle.meters.take_peaks();
            // Retombée douce, comme un vrai vu-mètre.
            self.meters = (i.max(self.meters.0 * 0.85), o.max(self.meters.1 * 0.85));

            let n = a.handle.tuner.slots();
            if let Ok(chunk) = a.handle.tuner.read_chunk(n) {
                let (x, y) = chunk.as_slices();
                self.tuner.push(x);
                self.tuner.push(y);
                chunk.commit_all();
            }
            if params.tuner {
                self.tuner_frame += 1;
                if self.tuner_frame % 3 == 0 {
                    self.pitch = self.tuner.detect(self.settings.a4);
                }
            }
            if a.run.stats.failed.load(Relaxed) {
                self.stop_audio();
                self.settings.autostart = false;
                self.error = Some("Le son s'est arrêté : la carte a peut-être été débranchée. Relance-le dans les réglages audio.".into());
            }
        }
        if self.settings != self.saved && self.last_save.elapsed() > Duration::from_secs(1) {
            self.save();
        }
    }

    fn save(&mut self) {
        match store::save_settings(&self.settings) {
            Ok(()) => self.saved = self.settings.clone(),
            Err(e) => self.error = Some(format!("Réglages non enregistrés : {e}")),
        }
        self.last_save = Instant::now();
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("OpenHamp").size(22.0).strong().color(ACCENT));
            ui.add_space(12.0);
            match &self.audio {
                Some(a) => {
                    if ui.button("⏹ Arrêter le son").clicked() {
                        self.stop_audio();
                        self.settings.autostart = false;
                        return;
                    }
                    let (avg, peak) = a.run.stats.take_load();
                    let xruns = a.run.stats.xruns.load(Relaxed);
                    ui.label(format!(
                        "{} · {} Hz · bloc {} · latence ≈ {:.1} ms · processeur {:.0} % (pointe {:.0} %)",
                        a.run.input_name,
                        a.run.sample_rate,
                        a.run.buffer,
                        a.run.estimated_latency_ms(),
                        avg * 100.0,
                        peak * 100.0
                    ));
                    let color = if xruns == 0 { DIM } else { Color32::from_rgb(230, 120, 60) };
                    ui.label(RichText::new(format!("craquements : {xruns}")).color(color))
                        .on_hover_text("Blocs que la carte son n'a pas reçus à temps. S'ils augmentent, choisis un bloc plus grand.");
                }
                None => {
                    if ui.button(RichText::new("▶ Démarrer le son").strong()).clicked() {
                        self.start_audio();
                    }
                    ui.label(RichText::new("Son arrêté").color(DIM));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("⚙ Réglages audio").clicked() {
                    self.show_audio = !self.show_audio;
                }
            });
        });
    }

    fn preset_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Preset");
            let mut chosen = None;
            egui::ComboBox::from_id_salt("preset")
                .width(220.0)
                .selected_text(if self.settings.preset_name.is_empty() { "—" } else { &self.settings.preset_name })
                .show_ui(ui, |ui| {
                    for name in &self.presets {
                        if ui.selectable_label(*name == self.settings.preset_name, name).clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                    if self.presets.is_empty() {
                        ui.label(RichText::new("Aucun preset enregistré").color(DIM));
                    }
                });
            if let Some(name) = chosen {
                match store::load_preset(&name) {
                    Some(p) => self.apply_preset(&name, p),
                    None => self.error = Some(format!("Le preset « {name} » est illisible")),
                }
            }
            ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("Nom du preset").desired_width(160.0));
            let name = store::clean_name(&self.new_name);
            let exists = self.presets.contains(&name);
            let label = if exists { "Mettre à jour" } else { "Enregistrer" };
            if ui.add_enabled(!name.is_empty(), egui::Button::new(label)).clicked() {
                match store::save_preset(&name, &self.settings.current) {
                    Ok(()) => {
                        self.settings.preset_name = name.clone();
                        self.presets = store::list_presets();
                        self.notice = Some(format!("Preset « {name} » enregistré"));
                    }
                    Err(e) => self.error = Some(format!("Preset non enregistré : {e}")),
                }
            }
            if ui.add_enabled(exists, egui::Button::new("Supprimer")).clicked() {
                match store::delete_preset(&name) {
                    Ok(()) => {
                        self.presets = store::list_presets();
                        if self.settings.preset_name == name {
                            self.settings.preset_name.clear();
                        }
                    }
                    Err(e) => self.error = Some(format!("Suppression impossible : {e}")),
                }
            }
            if ui.button("Tout réinitialiser").on_hover_text("Revient aux réglages d'usine (garde capture et IR)").clicked() {
                self.settings.current.params = Params::default();
            }
        });
    }

    fn audio_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_audio;
        egui::Window::new("Réglages audio").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            let running = self.audio.is_some();
            let cfg = &mut self.settings.audio;
            egui::Grid::new("audio").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Pilote");
                egui::ComboBox::from_id_salt("backend").selected_text(cfg.backend.name()).show_ui(ui, |ui| {
                    for &b in Backend::all() {
                        ui.selectable_value(&mut cfg.backend, b, b.name());
                    }
                });
                ui.end_row();

                if self.devices_for != Some(cfg.backend) && !running {
                    // L'énumération ASIO charge les pilotes : seulement son arrêté.
                    self.devices = list_devices(cfg.backend).unwrap_or_default();
                    self.devices_for = Some(cfg.backend);
                    if cfg.backend == Backend::Asio && cfg.input.is_empty() {
                        if let Some(d) = self.devices.first() {
                            cfg.input = d.name.clone();
                        }
                    }
                }
                let asio = cfg.backend == Backend::Asio;
                let device_combo = |ui: &mut egui::Ui, id: &str, value: &mut String, input: bool, devices: &[DeviceInfo]| {
                    egui::ComboBox::from_id_salt(id)
                        .width(280.0)
                        .selected_text(if value.is_empty() { "Par défaut" } else { value.as_str() })
                        .show_ui(ui, |ui| {
                            for d in devices.iter().filter(|d| asio || if input { d.inputs > 0 } else { d.outputs > 0 }) {
                                ui.selectable_value(value, d.name.clone(), &d.name);
                            }
                        });
                };
                ui.label(if asio { "Carte son" } else { "Entrée" });
                device_combo(ui, "input", &mut cfg.input, true, &self.devices);
                ui.end_row();
                if !asio {
                    ui.label("Sortie");
                    device_combo(ui, "output", &mut cfg.output, false, &self.devices);
                    ui.end_row();
                }
                let inputs = self.devices.iter().find(|d| d.name == cfg.input).map_or(2, |d| d.inputs.max(1));
                ui.label("Prise de la guitare");
                egui::ComboBox::from_id_salt("channel")
                    .selected_text(format!("Entrée {}", cfg.input_channel + 1))
                    .show_ui(ui, |ui| {
                        for c in 0..inputs {
                            ui.selectable_value(&mut cfg.input_channel, c, format!("Entrée {}", c + 1));
                        }
                    });
                ui.end_row();
                if asio {
                    ui.label("Fréquence");
                    egui::ComboBox::from_id_salt("rate").selected_text(format!("{} Hz", cfg.sample_rate)).show_ui(ui, |ui| {
                        for r in [44100, 48000, 88200, 96000] {
                            ui.selectable_value(&mut cfg.sample_rate, r, format!("{r} Hz"));
                        }
                    });
                    ui.end_row();
                }
                ui.label("Taille de bloc");
                egui::ComboBox::from_id_salt("buffer")
                    .selected_text(format!("{} échantillons", cfg.buffer))
                    .show_ui(ui, |ui| {
                        for b in [16, 32, 64, 128, 256, 512] {
                            let ms = b as f32 / cfg.sample_rate as f32 * 1000.0;
                            ui.selectable_value(&mut cfg.buffer, b, format!("{b} échantillons ({ms:.2} ms)"));
                        }
                    });
                ui.end_row();
            });
            ui.label(
                RichText::new("Plus le bloc est petit, plus le son est immédiat. S'il craque, prends la taille au-dessus.")
                    .color(DIM)
                    .small(),
            );
            ui.separator();
            ui.horizontal(|ui| {
                let label = if running { "Appliquer et redémarrer" } else { "▶ Démarrer le son" };
                if ui.button(RichText::new(label).strong()).clicked() {
                    self.start_audio();
                }
                if !running && ui.button("Actualiser la liste").clicked() {
                    self.devices_for = None;
                }
            });
            if running {
                ui.label(RichText::new("Arrête le son pour actualiser la liste des cartes.").color(DIM).small());
            }
        });
        self.show_audio = open;
    }

    fn rack(&mut self, ui: &mut egui::Ui) {
        let defaults = Params::default();
        let p = &mut self.settings.current.params;
        let mut pick_nam = false;
        let mut pick_ir = false;
        let mut default_ir = false;
        let mut clear_nam = false;

        ui.horizontal(|ui| {
            pedal(ui, "Entrée", None, |ui| {
                meter(ui, self.meters.0, "in");
                knob_db(ui, "Niveau", &mut p.input_db, -24.0..=24.0);
            });
            let tuner_title = if p.tuner { "Accordeur (sortie coupée)" } else { "Accordeur" };
            let shown = if p.tuner { self.pitch } else { None };
            let a4 = &mut self.settings.a4;
            pedal(ui, tuner_title, Some(&mut p.tuner), |ui| {
                tuner_display(ui, shown, a4);
            });
            pedal(ui, "Sortie", None, |ui| {
                knob_db(ui, "Volume", &mut p.output_db, -60.0..=12.0);
                meter(ui, self.meters.1, "out");
            });
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            pedal(ui, "Noise gate", Some(&mut p.gate.on), |ui| {
                knob(ui, "Seuil", &mut p.gate.threshold_db, -90.0..=-20.0, defaults.gate.threshold_db, |v| format!("{v:.0} dB"));
                knob(ui, "Relâche", &mut p.gate.release_ms, 20.0..=500.0, defaults.gate.release_ms, |v| format!("{v:.0} ms"));
            });
            pedal(ui, "Compresseur", Some(&mut p.comp.on), |ui| {
                knob10(ui, "Sustain", &mut p.comp.sustain, defaults.comp.sustain);
                knob10(ui, "Attaque", &mut p.comp.attack, defaults.comp.attack);
                knob_db(ui, "Niveau", &mut p.comp.level_db, -12.0..=12.0);
            });
            pedal(ui, "Overdrive", Some(&mut p.drive.on), |ui| {
                knob10(ui, "Drive", &mut p.drive.drive, defaults.drive.drive);
                knob10(ui, "Tonalité", &mut p.drive.tone, defaults.drive.tone);
                knob_db(ui, "Niveau", &mut p.drive.level_db, -12.0..=12.0);
            });
        });
        ui.add_space(8.0);

        pedal(ui, "Ampli", None, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut p.amp.source, AmpSource::Builtin, "Ampli intégré");
                    ui.selectable_value(&mut p.amp.source, AmpSource::Nam, "Capture NAM");
                    ui.selectable_value(&mut p.amp.source, AmpSource::Off, "Aucun");
                });
                ui.add_space(6.0);
                match p.amp.source {
                    AmpSource::Builtin => {
                        ui.horizontal(|ui| {
                            ui.label("Canal");
                            ui.selectable_value(&mut p.amp.channel, Channel::Clean, "Clair");
                            ui.selectable_value(&mut p.amp.channel, Channel::Crunch, "Crunch");
                            ui.selectable_value(&mut p.amp.channel, Channel::Lead, "Lead");
                        });
                        ui.horizontal(|ui| {
                            let a = &mut p.amp;
                            let d = defaults.amp;
                            knob10(ui, "Gain", &mut a.gain, d.gain);
                            knob10(ui, "Graves", &mut a.bass, d.bass);
                            knob10(ui, "Médiums", &mut a.mid, d.mid);
                            knob10(ui, "Aigus", &mut a.treble, d.treble);
                            knob10(ui, "Présence", &mut a.presence, d.presence);
                            knob10(ui, "Master", &mut a.master, d.master);
                        });
                    }
                    AmpSource::Nam => {
                        ui.horizontal(|ui| {
                            if ui.button("Charger une capture .nam…").clicked() {
                                pick_nam = true;
                            }
                            if ui.add_enabled(self.settings.current.nam.is_some(), egui::Button::new("Retirer")).clicked() {
                                clear_nam = true;
                            }
                            ui.label(&self.nam_status);
                        });
                        if self.nam_has_cab {
                            ui.label(RichText::new("Cette capture contient son baffle.").color(DIM).small());
                        }
                        ui.horizontal(|ui| {
                            knob_db(ui, "Entrée", &mut p.amp.nam_input_db, -24.0..=24.0);
                            knob_db(ui, "Sortie", &mut p.amp.nam_output_db, -24.0..=24.0);
                        });
                    }
                    AmpSource::Off => {
                        ui.label(RichText::new("Le son passe directement au baffle.").color(DIM));
                    }
                }
            });
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            pedal(ui, "Baffle", Some(&mut p.cab.on), |ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Charger une IR .wav…").clicked() {
                            pick_ir = true;
                        }
                        if ui.add_enabled(self.settings.current.ir.is_some(), egui::Button::new("Baffle intégré")).clicked() {
                            default_ir = true;
                        }
                    });
                    ui.label(RichText::new(&self.ir_status).color(DIM));
                });
                knob_db(ui, "Niveau", &mut p.cab.level_db, -24.0..=12.0);
            });
            pedal(ui, "Égaliseur", Some(&mut p.eq.on), |ui| {
                knob_db(ui, "110 Hz", &mut p.eq.low_db, -12.0..=12.0);
                knob_db(ui, "400 Hz", &mut p.eq.low_mid_db, -12.0..=12.0);
                knob_db(ui, "1,6 kHz", &mut p.eq.high_mid_db, -12.0..=12.0);
                knob_db(ui, "4,5 kHz", &mut p.eq.high_db, -12.0..=12.0);
            });
        });
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            pedal(ui, "Chorus", Some(&mut p.chorus.on), |ui| {
                knob(ui, "Vitesse", &mut p.chorus.rate_hz, 0.1..=5.0, defaults.chorus.rate_hz, |v| format!("{v:.2} Hz"));
                knob10(ui, "Profondeur", &mut p.chorus.depth, defaults.chorus.depth);
                knob10(ui, "Mélange", &mut p.chorus.mix, defaults.chorus.mix);
            });
            pedal(ui, "Delay", Some(&mut p.delay.on), |ui| {
                knob(ui, "Temps", &mut p.delay.time_ms, 20.0..=1500.0, defaults.delay.time_ms, |v| format!("{v:.0} ms"));
                knob(ui, "Répétitions", &mut p.delay.feedback, 0.0..=0.95, defaults.delay.feedback, |v| format!("{:.0} %", v * 100.0));
                knob10(ui, "Tonalité", &mut p.delay.tone, defaults.delay.tone);
                knob10(ui, "Mélange", &mut p.delay.mix, defaults.delay.mix);
            });
            pedal(ui, "Réverbération", Some(&mut p.reverb.on), |ui| {
                knob10(ui, "Durée", &mut p.reverb.decay, defaults.reverb.decay);
                knob10(ui, "Tonalité", &mut p.reverb.tone, defaults.reverb.tone);
                knob10(ui, "Mélange", &mut p.reverb.mix, defaults.reverb.mix);
            });
        });

        if pick_nam {
            if let Some(path) = rfd::FileDialog::new().add_filter("Capture NAM", &["nam"]).pick_file() {
                self.load_nam(path);
            }
        }
        if clear_nam {
            self.settings.current.nam = None;
            self.nam_status = "Aucune capture".into();
            self.nam_has_cab = false;
            if let Some(a) = &mut self.audio {
                a.handle.load_nam(None);
            }
        }
        if pick_ir {
            if let Some(path) = rfd::FileDialog::new().add_filter("Réponse impulsionnelle", &["wav"]).pick_file() {
                self.load_ir(path);
            }
        }
        if default_ir {
            self.settings.current.ir = None;
            self.ir_status = "Baffle intégré".into();
            if let Some(a) = &mut self.audio {
                a.handle.load_ir(None);
            }
        }
    }
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn tuner_display(ui: &mut egui::Ui, pitch: Option<Pitch>, a4: &mut f32) {
    ui.vertical(|ui| {
        ui.set_min_width(240.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(240.0, 64.0), egui::Sense::hover());
        let p = ui.painter_at(rect);
        let (note, cents) = match pitch {
            Some(x) => (format!("{}{}", x.note, x.octave), Some(x.cents)),
            None => ("—".to_string(), None),
        };
        let in_tune = cents.is_some_and(|c| c.abs() < 3.0);
        let color = if in_tune { Color32::from_rgb(90, 220, 120) } else { Color32::WHITE };
        p.text(rect.center_top() + egui::vec2(0.0, 20.0), egui::Align2::CENTER_CENTER, note, egui::FontId::proportional(30.0), color);
        let bar_y = rect.bottom() - 12.0;
        p.line_segment([egui::pos2(rect.left() + 10.0, bar_y), egui::pos2(rect.right() - 10.0, bar_y)], egui::Stroke::new(2.0, Color32::from_gray(70)));
        p.line_segment([egui::pos2(rect.center().x, bar_y - 8.0), egui::pos2(rect.center().x, bar_y + 8.0)], egui::Stroke::new(2.0, Color32::from_gray(140)));
        if let Some(c) = cents {
            let x = rect.center().x + c.clamp(-50.0, 50.0) / 50.0 * (rect.width() / 2.0 - 10.0);
            p.circle_filled(egui::pos2(x, bar_y), 6.0, if in_tune { color } else { ACCENT });
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(cents.map_or(String::new(), |c| format!("{c:+.0} cents"))).color(DIM));
            ui.add(egui::DragValue::new(a4).range(430.0..=450.0).speed(0.1).prefix("La = ").suffix(" Hz"));
        });
    });
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.tick();
        let ctx = ui.ctx().clone();
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            self.preset_bar(ui);
            ui.add_space(4.0);
        });
        if self.error.is_some() || self.notice.is_some() {
            egui::Panel::bottom("messages").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(e) = &self.error {
                        ui.label(RichText::new(format!("⚠ {e}")).color(Color32::from_rgb(240, 110, 90)));
                    } else if let Some(n) = &self.notice {
                        ui.label(RichText::new(n).color(ACCENT));
                    }
                    if ui.small_button("OK").clicked() {
                        self.error = None;
                        self.notice = None;
                    }
                });
            });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.rack(ui));
        });
        self.audio_window(&ctx);
        if self.audio.is_some() || self.loading > 0 || self.show_audio {
            // Vu-mètres et accordeur vivants.
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn on_exit(&mut self) {
        self.stop_audio();
        self.save();
    }
}
