//! Réglages et presets, enregistrés en JSON dans %APPDATA%\OpenHamp.

use crate::board::Board;
use openhamp_audio::AudioConfig;
use crate::catalog::Kind;
use openhamp_dsp::{Channel, Node, Params};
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
    /// Dernière série de presets d'usine déjà installée : un preset d'usine
    /// supprimé par l'utilisateur ne revient pas.
    pub factory: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio: AudioConfig::default(),
            autostart: false,
            current: Preset::default(),
            preset_name: String::new(),
            a4: 440.0,
            factory: 0,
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

// ------------------------------------------------------------ presets d'usine

const FACTORY: u32 = 1;

/// Rock à l'anglaise des années 70-80 : tête britannique en crunch, guitare
/// branchée presque directe, médiums en avant, peu de gain et une petite pièce.
fn hard_rock(lead: bool) -> Preset {
    let mut board = Board::default();
    board.remove(Kind::Fx(Node::Delay));
    if !lead {
        board.remove(Kind::Fx(Node::Drive));
    }
    let mut p = Params::default();
    p.gate.on = true;
    p.gate.threshold_db = -66.0;
    p.gate.release_ms = 150.0;
    p.amp.channel = Channel::Crunch;
    p.amp.bass = 0.45;
    p.amp.mid = 0.72;
    p.amp.presence = 0.55;
    p.amp.master = 0.5;
    p.cab.on = true;
    p.reverb.on = true;
    p.reverb.decay = 0.3;
    p.reverb.tone = 0.45;
    p.reverb.mix = 0.12;
    if lead {
        // Le soliste : même ampli, poussé par une saturation réglée en booster.
        p.amp.gain = 0.6;
        p.amp.treble = 0.66;
        p.drive.on = true;
        p.drive.drive = 0.15;
        p.drive.tone = 0.62;
        p.drive.level_db = 5.0;
        p.reverb.decay = 0.4;
        p.reverb.mix = 0.16;
        p.output_db = -10.0;
    } else {
        // La rythmique : peu de gain, des accords ouverts qui restent lisibles.
        p.amp.gain = 0.42;
        p.amp.treble = 0.6;
    }
    p.chain = board.chain();
    Preset { params: p, nam: None, ir: None, board }
}

/// Installe les presets d'usine pas encore proposés. Renvoie vrai si les
/// réglages ont changé.
pub fn install_factory(settings: &mut Settings) -> bool {
    if settings.factory >= FACTORY {
        return false;
    }
    let presets = [("ACDC Rythmique", hard_rock(false)), ("ACDC Solo", hard_rock(true))];
    for (name, preset) in presets {
        if load_preset(name).is_none() {
            let _ = save_preset(name, &preset);
        }
    }
    settings.factory = FACTORY;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_rock_presets_are_wired_to_the_output() {
        let rhythm = hard_rock(false);
        let lead = hard_rock(true);
        for p in [&rhythm, &lead] {
            assert!(p.params.chain.complete);
            assert!(p.params.chain.nodes().contains(&Node::Amp));
            assert!(!p.params.chain.nodes().contains(&Node::Delay));
            assert_eq!(p.params.chain, p.board.chain());
        }
        assert!(!rhythm.params.chain.nodes().contains(&Node::Drive));
        assert!(lead.params.chain.nodes().contains(&Node::Drive) && lead.params.drive.on);
        // Le preset survit à l'aller-retour JSON.
        let back: Preset = serde_json::from_str(&serde_json::to_string(&lead).unwrap()).unwrap();
        assert_eq!(back, lead);
    }
}
