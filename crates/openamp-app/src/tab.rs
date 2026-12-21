//! Bandeau de tablature : le site Songsterr dans une vue web (WebView2), avec une recherche
//! par l'API publique de Songsterr.
//!
//! On affiche le vrai site, avec le compte de l'utilisateur : les fonctions Plus marchent
//! normalement et on ne lit jamais le contenu des tablatures nous-mêmes.

use eframe::egui::{self, RichText};
use serde::Deserialize;
use std::sync::mpsc::{channel, Receiver, Sender};
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{WebContext, WebView, WebViewBuilder, WebViewExtWindows};

use crate::icons::{self, Icon};
use crate::webvol::WebVolume;
use crate::widgets::{ACCENT, DIM};

const HOME: &str = "https://www.songsterr.com/";
const SEARCH: &str = "https://www.songsterr.com/api/search";
const USER_AGENT: &str = concat!(
    "openAMP/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/polo5922/openAMP)"
);

pub struct Song {
    pub artist: String,
    pub title: String,
    pub url: String,
    pub guitar: bool,
}

#[derive(Deserialize)]
struct Found {
    records: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    song_id: u64,
    artist: String,
    title: String,
    #[serde(default)]
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Track {
    #[serde(default)]
    hash: String,
    #[serde(default)]
    views: u64,
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

impl Record {
    /// Adresse de la tablature, ouverte sur la piste de guitare la plus vue.
    fn into_song(self) -> Song {
        let best = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.hash.starts_with("guitar"))
            .max_by_key(|(_, t)| t.views)
            .map(|(i, _)| i);
        let mut url = format!(
            "https://www.songsterr.com/a/wsa/{}-{}-tab-s{}",
            slug(&self.artist),
            slug(&self.title),
            self.song_id
        );
        if let Some(i) = best {
            url.push_str(&format!("t{i}"));
        }
        Song { artist: self.artist, title: self.title, url, guitar: best.is_some() }
    }
}

fn search(query: &str) -> Result<Vec<Song>, String> {
    let body = ureq::get(SEARCH)
        .header("User-Agent", USER_AGENT)
        .query("pattern", query)
        .query("size", "30")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let found: Found = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(found.records.into_iter().map(Record::into_song).collect())
}

/// Où la vue web est, en pixels physiques, et la région où elle se montre.
#[derive(PartialEq)]
struct Placement {
    bounds: [i32; 4],
    region: Option<Vec<[i32; 4]>>,
}

pub struct TabPanel {
    pub open: bool,
    view: Option<WebView>,
    _context: Option<WebContext>,
    failed: Option<String>,
    query: String,
    results: Vec<Song>,
    searching: bool,
    search_error: Option<String>,
    tx: Sender<Result<Vec<Song>, String>>,
    rx: Receiver<Result<Vec<Song>, String>>,
    placed: Option<Placement>,
    visible: bool,
    view_rect: Option<egui::Rect>,
    volume: Option<WebVolume>,
    start_volume: f32,
    before_mute: f32,
}

impl Default for TabPanel {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            open: false,
            view: None,
            _context: None,
            failed: None,
            query: String::new(),
            results: vec![],
            searching: false,
            search_error: None,
            tx,
            rx,
            placed: None,
            visible: false,
            view_rect: None,
            volume: None,
            start_volume: 0.8,
            before_mute: 0.8,
        }
    }
}

fn view_id() -> egui::Id {
    egui::Id::unique("songsterr-view")
}

impl TabPanel {
    fn create(&mut self, frame: &eframe::Frame) {
        if self.view.is_some() || self.failed.is_some() {
            return;
        }
        let mut context = WebContext::new(Some(crate::store::dir().join("webview")));
        let built = WebViewBuilder::new_with_web_context(&mut context)
            .with_url(HOME)
            .with_visible(false)
            .with_devtools(false)
            .build_as_child(frame.embedded_views());
        match built {
            Ok(view) => {
                let mut browser = 0u32;
                // SAFETY: lecture d'une propriété de la vue web qu'on vient de créer.
                let found = unsafe { view.controller().CoreWebView2().and_then(|w| w.BrowserProcessId(&mut browser)) };
                if found.is_ok() && browser != 0 {
                    self.volume = Some(WebVolume::start(self.start_volume, browser));
                }
                self.view = Some(view);
                self._context = Some(context);
            }
            Err(e) => {
                self.failed = Some(format!(
                    "La vue web n'a pas démarré ({e}). Il faut le runtime Microsoft Edge WebView2."
                ))
            }
        }
    }

    fn go(&self, url: &str) {
        if let Some(v) = &self.view {
            let _ = v.load_url(url);
        }
    }

    fn script(&self, js: &str) {
        if let Some(v) = &self.view {
            let _ = v.evaluate_script(js);
        }
    }

    /// `volume` : volume du son de Songsterr, de 0 à 1, gardé dans les réglages.
    pub fn ui(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame, volume: &mut f32) {
        self.start_volume = *volume;
        self.create(frame);
        while let Ok(r) = self.rx.try_recv() {
            self.searching = false;
            match r {
                Ok(songs) => {
                    self.search_error = if songs.is_empty() { Some("Aucun résultat".into()) } else { None };
                    self.results = songs;
                }
                Err(e) => self.search_error = Some(format!("Recherche impossible : {e}")),
            }
        }

        ui.horizontal(|ui| {
            ui.label(RichText::new("Tablature").strong().color(ACCENT));
            ui.label(RichText::new("Songsterr").color(DIM));
            ui.add_space(8.0);
            if icons::icon_button(ui, Icon::Back).on_hover_text("Page précédente").clicked() {
                self.script("history.back()");
            }
            if icons::icon_button(ui, Icon::Forward).on_hover_text("Page suivante").clicked() {
                self.script("history.forward()");
            }
            if icons::icon_button(ui, Icon::Reload).on_hover_text("Recharger").clicked() {
                self.script("location.reload()");
            }
            if icons::icon_button(ui, Icon::Home).on_hover_text("Accueil Songsterr").clicked() {
                self.go(HOME);
            }
            ui.add_space(8.0);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Chercher un morceau ou un artiste")
                    .desired_width(260.0),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can = !self.query.trim().is_empty() && !self.searching;
            if (ui.add_enabled(can, egui::Button::new("Chercher")).clicked() || enter) && can {
                self.searching = true;
                self.search_error = None;
                let (q, tx, ctx) = (self.query.trim().to_string(), self.tx.clone(), ui.ctx().clone());
                std::thread::spawn(move || {
                    let _ = tx.send(search(&q));
                    ctx.request_repaint();
                });
            }
            if self.searching {
                ui.spinner();
            }
            if let Some(e) = &self.search_error {
                ui.label(RichText::new(e).color(DIM));
            }
        });
        ui.add_space(2.0);

        if let Some(e) = &self.failed {
            icons::label(ui, Icon::Warning, RichText::new(e.as_str()), egui::Color32::from_rgb(240, 110, 90));
            return;
        }
        ui.horizontal_top(|ui| {
            let h = ui.available_height();
            if !self.results.is_empty() {
                let mut chosen = None;
                let mut close = false;
                ui.vertical(|ui| {
                    ui.set_width(260.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} résultats", self.results.len())).color(DIM));
                        if icons::icon_flat(ui, Icon::Close).on_hover_text("Fermer la liste").clicked() {
                            close = true;
                        }
                    });
                    egui::ScrollArea::vertical().max_height(h - 24.0).show(ui, |ui| {
                        for (i, s) in self.results.iter().enumerate() {
                            let text = RichText::new(format!("{} — {}", s.artist, s.title));
                            let text = if s.guitar { text } else { text.color(DIM) };
                            let r = ui.add(egui::Button::new(text).frame(false).truncate());
                            if r.clicked() {
                                chosen = Some(i);
                            }
                        }
                    });
                });
                if let Some(i) = chosen {
                    self.go(&self.results[i].url);
                }
                if close {
                    self.results.clear();
                }
            }
            let side = 46.0;
            let size = egui::vec2((ui.available_width() - side - 6.0).max(0.0), h);
            let r = ui.add(egui::EmbeddedView::new(view_id()).size(size).above());
            self.view_rect = Some(r.rect);
            ui.vertical_centered(|ui| {
                ui.set_width(side);
                let icon = if *volume <= 0.0 { Icon::Mute } else { Icon::Volume };
                let mute = icons::icon_flat(ui, icon).on_hover_text("Couper ou remettre le son");
                ui.spacing_mut().slider_width = (h - 56.0).max(40.0);
                let mut pct = *volume * 100.0;
                let changed = ui
                    .add(egui::Slider::new(&mut pct, 0.0..=100.0).vertical().show_value(false))
                    .on_hover_text("Volume du lecteur Songsterr")
                    .changed();
                if changed {
                    *volume = pct / 100.0;
                } else if mute.clicked() {
                    if *volume > 0.0 {
                        self.before_mute = *volume;
                        *volume = 0.0;
                    } else {
                        *volume = if self.before_mute > 0.0 { self.before_mute } else { 0.8 };
                    }
                }
                ui.label(RichText::new(format!("{:.0} %", *volume * 100.0)).small().color(DIM));
            });
        });
        if let Some(v) = &self.volume {
            v.set(*volume);
        }
    }

    /// Appelé quand l'utilisateur clique dans egui : rend le clavier à la fenêtre d'openAMP.
    pub fn release_focus(&self, ctx: &egui::Context) {
        let Some(v) = &self.view else { return };
        let pressed = ctx.input(|i| i.pointer.any_pressed());
        let pos = ctx.input(|i| i.pointer.interact_pos());
        if pressed {
            let inside = matches!((self.view_rect, pos), (Some(r), Some(p)) if self.open && r.contains(p));
            if !inside {
                let _ = v.focus_parent();
            }
        }
    }

    /// Place la vue web là où egui a réservé sa place, et la cache sous les fenêtres et menus
    /// d'egui qui passent par-dessus.
    pub fn place(&mut self, ctx: &egui::Context, output: &egui::FullOutput) {
        let Some(view) = &self.view else { return };
        let ppp = ctx.pixels_per_point();
        let shown = output.platform_output.embedded_views.iter().find(|v| v.id == view_id());
        let Some(shown) = shown.filter(|_| self.open) else {
            if self.visible {
                let _ = view.set_visible(false);
                self.visible = false;
            }
            return;
        };
        let px = |r: egui::Rect| {
            [
                (r.min.x * ppp).round() as i32,
                (r.min.y * ppp).round() as i32,
                (r.max.x * ppp).round() as i32,
                (r.max.y * ppp).round() as i32,
            ]
        };
        let bounds = px(shown.visible);
        let areas = shown.view_input_and_paint_areas();
        let region = if areas.len() == 1 && areas[0] == shown.visible {
            None
        } else {
            Some(
                areas
                    .iter()
                    .map(|a| {
                        let [x0, y0, x1, y1] = px(*a);
                        [x0 - bounds[0], y0 - bounds[1], x1 - bounds[0], y1 - bounds[1]]
                    })
                    .collect(),
            )
        };
        let placement = Placement { bounds, region };
        if self.placed.as_ref() != Some(&placement) {
            let [x0, y0, x1, y1] = bounds;
            let _ = view.set_bounds(wry::Rect {
                position: PhysicalPosition::new(x0, y0).into(),
                size: PhysicalSize::new((x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32).into(),
            });
            set_region(view, placement.region.as_deref());
            self.placed = Some(placement);
        }
        if !self.visible {
            let _ = view.set_visible(true);
            self.visible = true;
        }
    }
}

/// Découpe la fenêtre de la vue web : elle ne se montre et ne prend les clics que dans `rects`
/// (relatifs à son coin), ou partout si `None`.
fn set_region(view: &WebView, rects: Option<&[[i32; 4]]>) {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
    let hwnd = view.hwnd();
    unsafe {
        match rects {
            None => {
                SetWindowRgn(hwnd, None, true);
            }
            Some(rects) => {
                let region = CreateRectRgn(0, 0, 0, 0);
                for &[x0, y0, x1, y1] in rects {
                    let part = CreateRectRgn(x0, y0, x1, y1);
                    CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
                    let _ = DeleteObject(part.into());
                }
                // Windows garde la région : on ne la libère pas.
                SetWindowRgn(hwnd, Some(region), true);
            }
        }
    }
}
