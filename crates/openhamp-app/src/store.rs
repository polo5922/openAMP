//! Réglages et presets, enregistrés en JSON dans %APPDATA%\OpenHamp.

use crate::board::Board;
use openhamp_audio::AudioConfig;
use openhamp_dsp::Params;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub params: Params,
    pub nam: Option<PathBuf>,
    pub ir: Option<PathBuf>,
    /// Appareils posés et câbles : l'ordre de la chaîne en découle.
    pub board: Board,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub audio: AudioConfig,
    /// Relance le son au démarrage s'il tournait à la fermeture.
    pub autostart: bool,
    pub current: Preset,
    pub preset_name: String,
    pub a4: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio: AudioConfig::default(),
            autostart: false,
            current: Preset::default(),
            preset_name: String::new(),
            a4: 440.0,
        }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| ".".into());
    base.join("OpenHamp")
}

fn presets_dir() -> PathBuf {
    dir().join("presets")
}

fn read<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let dir = path.parent().ok_or("chemin invalide")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    // Écriture puis renommage : un plantage ne laisse jamais un fichier à moitié écrit.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn load_settings() -> Settings {
    read(&dir().join("settings.json")).unwrap_or_default()
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    write(&dir().join("settings.json"), s)
}

/// Garde lettres, chiffres, espaces et tirets : le nom sert de nom de fichier.
pub fn clean_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn list_presets() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(presets_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "json").then(|| p.file_stem()?.to_str().map(String::from))?
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

pub fn load_preset(name: &str) -> Option<Preset> {
    read(&presets_dir().join(format!("{name}.json")))
}

pub fn save_preset(name: &str, p: &Preset) -> Result<(), String> {
    write(&presets_dir().join(format!("{name}.json")), p)
}

pub fn delete_preset(name: &str) -> Result<(), String> {
    std::fs::remove_file(presets_dir().join(format!("{name}.json"))).map_err(|e| e.to_string())
}
