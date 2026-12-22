#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod board;
mod icons;
mod catalog;
mod gear;
mod store;
mod tab;
mod webvol;
mod widgets;

use eframe::egui::{self, Color32, RichText};
use openamp_audio::{list_devices, list_mic_targets, Backend, DeviceInfo, MicTarget, Running, VirtualMic};
use openamp_dsp::engine::NamAmp;
use openamp_dsp::tuner::{Pitch, Tuner};
use openamp_dsp::*;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use board::{Action, BoardUi};
use icons::Icon;
use catalog::*;
use store::{Preset, Settings};
use widgets::*;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("openAMP")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/openamp.png"))
                    .unwrap_or_default(),
            ),
        ..Default::default()
    };
    eframe::run_native("openAMP", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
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
    mic: Option<VirtualMic>,
    /// Pourquoi le micro virtuel ne marche pas ; il faut une action pour réessayer.
    mic_error: Option<String>,
    mic_targets: Option<Vec<MicTarget>>,
    mic_peak: f32,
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
    board_ui: BoardUi,
    show_pedals: bool,
    show_amps: bool,
    tab: tab::TabPanel,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        gear::install_fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let mut settings = store::load_settings();
        store::install_factory(&mut settings);
        let (tx, rx) = channel();
        let mut app = Self {
            saved: settings.clone(),
            last_save: Instant::now(),
            audio: None,
            mic: None,
            mic_error: None,
            mic_targets: None,
            mic_peak: 0.0,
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
            board_ui: BoardUi::default(),
            show_pedals: true,
            show_amps: true,
            tab: tab::TabPanel::default(),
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
        match openamp_audio::start(&self.settings.audio, self.settings.current.params) {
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
                self.start_mic();
                self.reload_files();
            }
            Err(e) => {
                self.error = Some(e);
                self.settings.autostart = false;
            }
        }
    }

    /// (Re)lance le micro virtuel si on l'a demandé et que le son tourne.
    fn start_mic(&mut self) {
        self.mic = None;
        self.mic_error = None;
        self.mic_peak = 0.0;
        let Some(a) = &self.audio else { return };
        if !self.settings.mic.on {
            return;
        }
        match VirtualMic::start(&self.settings.mic, a.run.tap.clone()) {
            Ok(m) => self.mic = Some(m),
            Err(e) => self.mic_error = Some(e),
        }
    }

    /// Allume ou éteint le micro virtuel, en choisissant un câble si besoin.
    fn set_mic(&mut self, on: bool) {
        self.settings.mic.on = on;
        if on && self.settings.mic.device.is_empty() {
            let targets = self.mic_targets.get_or_insert_with(|| list_mic_targets().unwrap_or_default());
            if let Some(t) = targets.iter().find(|t| t.is_virtual) {
                self.settings.mic.device = t.name.clone();
            }
        }
        self.start_mic();
    }

    fn stop_audio(&mut self) {
        self.mic = None;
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
        self.board_ui.fit_next_frame();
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
        let chain = self.settings.current.board.chain();
        self.settings.current.params.chain = chain;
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
        if let Some(m) = &self.mic {
            m.set_gain(self.settings.mic.gain_db);
            self.mic_peak = m.take_peak().max(self.mic_peak * 0.85);
            if m.failed() {
                self.mic = None;
                self.mic_error = Some("Windows a coupé le micro virtuel : le câble a changé ou disparu".into());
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
            ui.label(RichText::new("openAMP").size(22.0).strong().color(ACCENT));
            ui.add_space(12.0);
            match &self.audio {
                Some(a) => {
                    if icons::button(ui, Icon::Stop, "Arrêter le son").clicked() {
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
                    if icons::button(ui, Icon::Play, RichText::new("Démarrer le son").strong()).clicked() {
                        self.start_audio();
                    }
                    ui.label(RichText::new("Son arrêté").color(DIM));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                icons::toggle(ui, &mut self.show_amps, Icon::PanelRight, "Amplis");
                icons::toggle(ui, &mut self.show_pedals, Icon::PanelLeft, "Pédales");
                icons::toggle(ui, &mut self.tab.open, Icon::Tab, "Tablature")
                    .on_hover_text("Afficher Songsterr en haut de la fenêtre (F2)");
                if icons::button(ui, Icon::Gear, "Réglages audio").clicked() {
                    self.show_audio = !self.show_audio;
                }
                let mut on = self.settings.mic.on;
                let help = match (&self.mic, &self.mic_error) {
                    (Some(_), _) => "Micro virtuel en marche : tes autres logiciels peuvent recevoir le son. Clique pour couper.".to_string(),
                    (None, Some(e)) => format!("Micro virtuel : {e}"),
                    _ => "Envoyer le son vers un micro virtuel, pour un stream ou un appel".to_string(),
                };
                let icon = if on && self.mic_error.is_some() { Icon::Warning } else { Icon::Mic };
                if icons::toggle(ui, &mut on, icon, "Micro").on_hover_text(help).clicked() {
                    self.set_mic(on);
                    // Sans câble qui marche, les réglages expliquent quoi faire.
                    let bad = self.mic_targets.iter().flatten().any(|t| t.mismatch && t.name == self.settings.mic.device);
                    if on && (self.settings.mic.device.is_empty() || self.mic_error.is_some() || bad) {
                        self.show_audio = true;
                    }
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
                self.settings.current.board = board::Board::default();
                self.board_ui.fit_next_frame();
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
                let go = if running {
                    ui.button(RichText::new("Appliquer et redémarrer").strong())
                } else {
                    icons::button(ui, Icon::Play, RichText::new("Démarrer le son").strong())
                };
                if go.clicked() {
                    self.start_audio();
                }
                if !running && ui.button("Actualiser la liste").clicked() {
                    self.devices_for = None;
                }
            });
            if running {
                ui.label(RichText::new("Arrête le son pour actualiser la liste des cartes.").color(DIM).small());
            }
            ui.separator();
            self.mic_settings(ui);
        });
        self.show_audio = open;
    }

    fn mic_settings(&mut self, ui: &mut egui::Ui) {
        let warn = Color32::from_rgb(230, 160, 70);
        ui.set_max_width(ui.available_width().min(430.0));
        icons::label(ui, Icon::Mic, RichText::new("Micro virtuel").strong(), ACCENT);
        let mut on = self.settings.mic.on;
        if ui.checkbox(&mut on, "Envoyer aussi le son vers un micro virtuel").changed() {
            self.set_mic(on);
        }
        if !on {
            return;
        }
        let targets = self.mic_targets.get_or_insert_with(|| list_mic_targets().unwrap_or_default()).clone();
        let before = self.settings.mic.device.clone();
        egui::Grid::new("mic").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            let cfg = &mut self.settings.mic;
            ui.label("Câble");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("mic_device")
                    .width(270.0)
                    .truncate()
                    .selected_text(if cfg.device.is_empty() { "Aucun" } else { cfg.device.as_str() })
                    .show_ui(ui, |ui| {
                        for t in &targets {
                            let label = if t.is_virtual { t.name.clone() } else { format!("{} : vraie sortie", t.name) };
                            ui.selectable_value(&mut cfg.device, t.name.clone(), label);
                        }
                    });
                if icons::icon_button(ui, Icon::Reload).on_hover_text("Chercher à nouveau les câbles et relancer").clicked() {
                    self.mic_targets = None;
                }
            });
            ui.end_row();
            ui.label("Niveau");
            ui.add(egui::Slider::new(&mut cfg.gain_db, -24.0..=24.0).suffix(" dB").fixed_decimals(1))
                .on_hover_text("S'ajoute au volume de la SORTIE, sans changer ce que tu entends.");
            ui.end_row();
            ui.label("Envoyé");
            let (bar, _) = ui.allocate_exact_size(egui::vec2(270.0, 8.0), egui::Sense::hover());
            level_bar(ui.painter(), bar, if self.mic.is_some() { self.mic_peak } else { 0.0 });
            ui.end_row();
        });
        if self.mic_targets.is_none() {
            // Liste redemandée : reprend aussi un câble qui vient d'être installé.
            self.set_mic(true);
        } else if before != self.settings.mic.device {
            self.start_mic();
        }

        let chosen = targets.iter().find(|t| t.name == self.settings.mic.device);
        if let Some(e) = &self.mic_error {
            icons::label(ui, Icon::Warning, RichText::new(e), warn);
        }
        match chosen {
            Some(t) if t.mismatch => {
                icons::label(
                    ui,
                    Icon::Warning,
                    RichText::new(format!(
                        "Windows règle les deux bouts de ce câble différemment : le son arriverait ralenti et haché. \
                         Dans l'onglet Enregistrement, ouvre « {} », puis Propriétés, Avancé, et choisis « 2 canaux, 48000 Hz ». \
                         Ensuite, clique sur le bouton d'actualisation ci-dessus.",
                        t.mic.as_deref().unwrap_or_default()
                    )),
                    warn,
                );
                if ui.button("Ouvrir les réglages de son de Windows").clicked() {
                    if let Err(e) = std::process::Command::new("control.exe").arg("mmsys.cpl,,1").spawn() {
                        self.error = Some(format!("Réglages de Windows introuvables : {e}"));
                    }
                }
            }
            Some(t) if t.is_virtual => {
                if let (Some(m), Some(mic)) = (&self.mic, &t.mic) {
                    ui.label("Dans OBS, Discord ou un autre logiciel, choisis ce micro :");
                    ui.label(RichText::new(mic).strong());
                    if m.gaps() > 0 {
                        ui.label(RichText::new(format!("Coupures de l'envoi : {}", m.gaps())).color(DIM).small());
                    }
                }
            }
            Some(_) => {
                icons::label(
                    ui,
                    Icon::Warning,
                    RichText::new("C'est une vraie sortie, pas un câble virtuel : tu entendras le son en double et aucun micro ne le recevra."),
                    warn,
                );
            }
            None => {}
        }
        if self.audio.is_none() {
            ui.label(RichText::new("L'envoi commencera quand le son sera démarré.").color(DIM));
        }
        if !targets.iter().any(|t| t.is_virtual) {
            icons::label(
                ui,
                Icon::Warning,
                RichText::new("Aucun câble virtuel sur ce PC. Windows ne laisse créer un micro qu'à un pilote : installe VB-CABLE, gratuit, puis actualise."),
                warn,
            );
        }
        if !targets.iter().any(|t| t.is_virtual && !t.mismatch) {
            if targets.iter().any(|t| t.is_virtual) {
                ui.label("Autre solution, sans ce réglage : VB-CABLE, un câble virtuel gratuit.");
            }
            ui.hyperlink_to("Page officielle de VB-CABLE", "https://vb-audio.com/Cable/");
        }
        ui.label(
            RichText::new("Dans l'autre logiciel, coupe la réduction de bruit et l'annulation d'écho : elles abîment la guitare.")
                .color(DIM)
                .small(),
        );
    }

    /// Actions demandées par le pédalier ou les panneaux.
    fn run_actions(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::PickNam => {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Capture NAM", &["nam"]).pick_file() {
                        self.load_nam(path);
                    }
                }
                Action::PickIr => {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Réponse impulsionnelle", &["wav"]).pick_file() {
                        self.load_ir(path);
                    }
                }
                Action::DefaultIr => {
                    self.settings.current.ir = None;
                    self.ir_status = "Baffle intégré".into();
                    if let Some(a) = &mut self.audio {
                        a.handle.load_ir(None);
                    }
                }
                Action::InputChannel(c) => {
                    if self.settings.audio.input_channel != c {
                        self.settings.audio.input_channel = c;
                        if self.audio.is_some() {
                            self.start_audio();
                        }
                    }
                }
                Action::OpenAudio => self.show_audio = true,
            }
        }
    }

    fn input_count(&self) -> u16 {
        let cfg = &self.settings.audio;
        self.devices.iter().find(|d| d.name == cfg.input).map_or(2, |d| d.inputs.max(1))
    }

    fn board(&mut self, ui: &mut egui::Ui) {
        let nam = if self.settings.current.nam.is_some() { self.nam_status.clone() } else { String::new() };
        let ir = if self.settings.current.ir.is_some() { self.ir_status.clone() } else { String::new() };
        let inputs = self.input_count();
        let cur = &mut self.settings.current;
        let mut cx = board::Ctx {
            board: &mut cur.board,
            params: &mut cur.params,
            meters: self.meters,
            pitch: self.pitch,
            a4: &mut self.settings.a4,
            input_channel: self.settings.audio.input_channel,
            inputs,
            ir_name: &ir,
            nam_name: &nam,
            actions: vec![],
        };
        if board::show(ui, &mut self.board_ui, &mut cx) {
            ui.ctx().request_repaint();
        }
        let actions = std::mem::take(&mut cx.actions);
        self.run_actions(actions);
    }

    /// Panneau de gauche : les pédales, avec ce qu'elles font.
    fn pedals_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("PÉDALES").strong().size(16.0).color(ACCENT));
        ui.label(RichText::new("Glisse une pédale sur la planche, ou utilise « Ajouter ». Survole un bouton pour savoir ce qu'il fait.").small().color(DIM));
        ui.add_space(6.0);
        let mut actions = vec![];
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for kind in Kind::PEDALS {
                let on_board = self.settings.current.board.has(kind);
                let params = self.settings.current.params;
                card(ui, |ui| {
                    let l = look(kind);
                    ui.horizontal(|ui| {
                        ui.dnd_drag_source(egui::Id::unique(("drag", kind)), kind, |ui| {
                            board::thumbnail(ui, kind, &params, 124.0);
                        })
                        .response
                        .on_hover_text("Glisser sur la planche");
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(l.name).strong().size(17.0));
                            ui.label(RichText::new(l.label).small().color(DIM));
                            ui.add_space(4.0);
                            ui.label(l.summary);
                        });
                    });
                    ui.add_space(4.0);
                    icons::label(ui, Icon::Tip, RichText::new(l.tip).italics(), Color32::from_gray(185));
                    let mut copy = params;
                    let ks = knobs(kind, &mut copy);
                    if !ks.is_empty() {
                        egui::CollapsingHeader::new(RichText::new("Les réglages").strong())
                            .id_salt(("knobs", kind))
                            .show(ui, |ui| {
                                for k in ks {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(k.label).strong().color(ACCENT));
                                        ui.label(k.desc);
                                    });
                                }
                            });
                    }
                    ui.horizontal(|ui| {
                        if on_board {
                            icons::label(ui, Icon::Check, RichText::new("Sur le pédalier"), Color32::from_rgb(120, 210, 130));
                            if ui.small_button("Retirer").clicked() {
                                actions.push((kind, false));
                            }
                        } else if ui.button("Ajouter au pédalier").clicked() {
                            actions.push((kind, true));
                        }
                    });
                });
            }
        });
        for (kind, add) in actions {
            let b = &mut self.settings.current.board;
            if add {
                b.insert(kind, None);
            } else {
                b.remove(kind);
                if kind == Kind::Tuner {
                    self.settings.current.params.tuner = false;
                }
            }
        }
    }

    /// Panneau de droite : les amplis et le baffle.
    fn amps_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        ui.label(RichText::new("AMPLIS").strong().size(16.0).color(ACCENT));
        ui.label(RichText::new("Choisis la tête sur laquelle la chaîne se branche. Ses réglages se font sur la planche.").small().color(DIM));
        ui.add_space(6.0);
        let mut actions = vec![];
        let mut plug = None;
        let mut cab = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let p = self.settings.current.params;
            let amp_on_board = self.settings.current.board.has(Kind::Fx(Node::Amp));
            for m in AMPS {
                let a = amp_look(m);
                let active = amp_on_board && current_amp(&p) == m;
                card(ui, |ui| {
                    let nam = if self.settings.current.nam.is_some() { self.nam_status.as_str() } else { "Aucune capture chargée" };
                    board::amp_portrait(ui, m, &p, nam);
                    ui.label(RichText::new(a.name).strong().size(17.0));
                    ui.label(RichText::new(a.style).strong());
                    ui.label(a.sound);
                    icons::label(ui, Icon::Pick, RichText::new(a.for_what).italics(), Color32::from_gray(185));
                    if m == AmpModel::Nam {
                        let name = if self.settings.current.nam.is_some() { self.nam_status.as_str() } else { "Aucune capture chargée" };
                        ui.label(RichText::new(name).color(DIM));
                        if self.nam_has_cab {
                            ui.label(RichText::new("Cette capture contient son baffle : éteins le baffle (Cabinet).").small().color(DIM));
                        }
                    }
                    let mut copy = p;
                    board::select_amp(&mut copy, m);
                    egui::CollapsingHeader::new(RichText::new("Les réglages").strong())
                        .id_salt(("amp-knobs", a.name))
                        .show(ui, |ui| {
                            for k in knobs(Kind::Fx(Node::Amp), &mut copy) {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(k.label).strong().color(ACCENT));
                                    ui.label(k.desc);
                                });
                            }
                        });
                    ui.horizontal(|ui| {
                        if active {
                            icons::label(ui, Icon::Check, RichText::new("Branché"), Color32::from_rgb(120, 210, 130));
                        } else if ui.button("Brancher cet ampli").clicked() {
                            plug = Some(m);
                        }
                        if m == AmpModel::Nam && ui.button("Charger une capture…").clicked() {
                            plug = Some(m);
                            actions.push(Action::PickNam);
                        }
                    });
                });
            }

            ui.add_space(8.0);
            ui.label(RichText::new("BAFFLE").strong().size(16.0).color(ACCENT));
            let l = look(Kind::Fx(Node::Cab));
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    board::cab_portrait(ui, &p, 96.0);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(l.name).strong().size(17.0));
                        ui.label(l.summary);
                    });
                });
                icons::label(ui, Icon::Tip, RichText::new(l.tip).italics(), Color32::from_gray(185));
                let name = if self.settings.current.ir.is_some() { self.ir_status.as_str() } else { "Baffle intégré" };
                ui.label(RichText::new(format!("Son : {name}")).color(DIM));
                ui.horizontal(|ui| {
                    if ui.button("Charger une IR .wav…").clicked() {
                        actions.push(Action::PickIr);
                    }
                    if ui.add_enabled(self.settings.current.ir.is_some(), egui::Button::new("Baffle intégré")).clicked() {
                        actions.push(Action::DefaultIr);
                    }
                });
                let has = self.settings.current.board.has(Kind::Fx(Node::Cab));
                if has {
                    if ui.small_button("Retirer du pédalier").clicked() {
                        cab = Some(false);
                    }
                } else if ui.button("Ajouter au pédalier").clicked() {
                    cab = Some(true);
                }
            });
        });
        let cur = &mut self.settings.current;
        if let Some(m) = plug {
            board::select_amp(&mut cur.params, m);
            cur.board.insert(Kind::Fx(Node::Amp), None);
        }
        match cab {
            Some(true) => cur.board.insert(Kind::Fx(Node::Cab), None),
            Some(false) => cur.board.remove(Kind::Fx(Node::Cab)),
            None => {}
        }
        self.run_actions(actions);
    }
}

/// Carte d'un panneau latéral.
fn card(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(Color32::from_rgb(30, 31, 35))
        .stroke(egui::Stroke::new(1.0, Color32::from_gray(52)))
        .corner_radius(8)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    ui.add_space(8.0);
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.tick();
        let ctx = ui.ctx().clone();
        egui::Panel::top("top").show(ui, |ui| {
            ui.add_space(4.0);
            self.top_bar(ui);
            self.preset_bar(ui);
            ui.add_space(4.0);
        });
        if ctx.input(|i| i.key_pressed(egui::Key::F2)) {
            self.tab.open = !self.tab.open;
        }
        if self.tab.open {
            egui::Panel::top("tab")
                .resizable(true)
                .default_size(494.0)
                .size_range(160.0..=900.0)
                .show(ui, |ui| self.tab.ui(ui, frame, &mut self.settings.tab_volume));
        }
        self.tab.release_focus(&ctx);
        if self.error.is_some() || self.notice.is_some() {
            egui::Panel::bottom("messages").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(e) = &self.error {
                        icons::label(ui, Icon::Warning, RichText::new(e.as_str()), Color32::from_rgb(240, 110, 90));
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
        if self.show_pedals {
            egui::Panel::left("pedals")
                .resizable(true)
                .default_size(320.0)
                .size_range(240.0..=520.0)
                .show(ui, |ui| self.pedals_panel(ui));
        }
        if self.show_amps {
            egui::Panel::right("amps")
                .resizable(true)
                .default_size(320.0)
                .size_range(240.0..=520.0)
                .show(ui, |ui| self.amps_panel(ui));
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(40, 26, 16)))
            .show(ui, |ui| self.board(ui));
        self.audio_window(&ctx);
        if self.audio.is_some() || self.loading > 0 || self.show_audio {
            // Vu-mètres et accordeur vivants.
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        self.tab.place(ctx, output);
    }

    fn on_exit(&mut self) {
        self.stop_audio();
        self.save();
    }
}
