//! Réglages et presets, enregistrés en JSON dans %APPDATA%\openAMP.

use crate::board::Board;
use openamp_audio::{AudioConfig, MicConfig};
use crate::catalog::Kind;
use openamp_dsp::{Channel, Node, Params};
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
    /// Copie du son vers un micro virtuel.
    pub mic: MicConfig,
    /// Relance le son au démarrage s'il tournait à la fermeture.
    pub autostart: bool,
    pub current: Preset,
    pub preset_name: String,
    pub a4: f32,
    /// Dernière série de presets d'usine déjà installée : un preset d'usine
    /// supprimé par l'utilisateur ne revient pas.
    pub factory: u32,
    /// Volume du lecteur Songsterr du bandeau de tablature, de 0 à 1.
    pub tab_volume: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio: AudioConfig::default(),
            mic: MicConfig::default(),
            autostart: false,
            current: Preset::default(),
            preset_name: String::new(),
            a4: 440.0,
            factory: 0,
            tab_volume: 0.8,
        }
    }
}

fn appdata() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| ".".into())
}

pub fn dir() -> PathBuf {
    appdata().join("openAMP")
}

/// L'app s'appelait OpenHamp : au premier lancement sous le nouveau nom, on
/// recopie réglages et presets de l'ancien dossier (laissé en place).
fn migrate_old_dir() {
    let (old, new) = (appdata().join("OpenHamp"), dir());
    if new.exists() || !old.is_dir() {
        return;
    }
    fn copy(from: &Path, to: &Path) {
        let _ = std::fs::create_dir_all(to);
        for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                copy(&path, &to.join(entry.file_name()));
            } else {
                let _ = std::fs::copy(&path, to.join(entry.file_name()));
            }
        }
    }
    copy(&old, &new);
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
    migrate_old_dir();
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
//
// Des sons « à la manière de » groupes connus, faits avec l'ampli intégré.
// Chaque série a un numéro : une mise à jour n'installe que les nouvelles
// séries, et un preset d'usine supprimé ne revient pas.

use openamp_dsp::Node::*;

/// Pédalier par défaut réduit aux effets `nodes` (l'accordeur reste), câblé
/// dans l'ordre habituel, puis réglé par `tune`.
fn build(nodes: &[Node], tune: impl FnOnce(&mut Params)) -> Preset {
    let mut board = Board::default();
    for n in Node::ALL {
        if !nodes.contains(&n) {
            board.remove(Kind::Fx(n));
        }
    }
    for &n in nodes {
        board.insert(Kind::Fx(n), None);
    }
    let mut p = Params::default();
    // Tout part éteint ou neutre : chaque preset allume ce dont il a besoin.
    p.gate.on = nodes.contains(&Gate);
    p.comp.on = false;
    p.drive.on = false;
    p.eq.on = false;
    p.chorus.on = false;
    p.delay.on = false;
    p.reverb.on = false;
    p.cab.on = true;
    tune(&mut p);
    p.chain = board.chain();
    Preset { params: p, nam: None, ir: None, board }
}

fn amp(p: &mut Params, channel: Channel, gain: f32, bass: f32, mid: f32, treble: f32, presence: f32) {
    p.amp.channel = channel;
    p.amp.gain = gain;
    p.amp.bass = bass;
    p.amp.mid = mid;
    p.amp.treble = treble;
    p.amp.presence = presence;
    p.amp.master = 0.5;
}

fn reverb(p: &mut Params, decay: f32, tone: f32, mix: f32) {
    p.reverb = openamp_dsp::ReverbParams { on: true, decay, tone, mix };
}

fn delay(p: &mut Params, time_ms: f32, feedback: f32, tone: f32, mix: f32) {
    p.delay = openamp_dsp::DelayParams { on: true, time_ms, feedback, tone, mix };
}

fn drive(p: &mut Params, amount: f32, tone: f32, level_db: f32) {
    p.drive = openamp_dsp::DriveParams { on: true, drive: amount, tone, level_db };
}

fn gate(p: &mut Params, threshold_db: f32, release_ms: f32) {
    p.gate.threshold_db = threshold_db;
    p.gate.release_ms = release_ms;
}

/// Série 1 : hard rock à l'anglaise.
fn acdc(lead: bool) -> Preset {
    let nodes: &[Node] = if lead { &[Gate, Drive, Amp, Cab, Reverb] } else { &[Gate, Amp, Cab, Reverb] };
    build(nodes, |p| {
        gate(p, -66.0, 150.0);
        if lead {
            // Le soliste : même ampli, poussé par une saturation réglée en booster.
            amp(p, Channel::Crunch, 0.6, 0.45, 0.72, 0.66, 0.55);
            drive(p, 0.15, 0.62, 5.0);
            reverb(p, 0.4, 0.45, 0.16);
            p.output_db = -10.0;
        } else {
            // La rythmique : peu de gain, des accords ouverts qui restent lisibles.
            amp(p, Channel::Crunch, 0.42, 0.45, 0.72, 0.6, 0.55);
            reverb(p, 0.3, 0.45, 0.12);
        }
    })
}

/// Série 2 : les grands groupes de rock.
fn legends() -> Vec<(&'static str, Preset)> {
    vec![
        // Thrash des années 80 : beaucoup de gain, médiums creusés, graves
        // serrés, gate rapide pour des silences nets entre les riffs.
        ("Metallica Rythmique", build(&[Gate, Amp, Cab, Eq], |p| {
            gate(p, -50.0, 50.0);
            amp(p, Channel::Lead, 0.74, 0.62, 0.25, 0.64, 0.62);
            p.eq = openamp_dsp::EqParams { on: true, low_db: 2.0, low_mid_db: -3.0, high_mid_db: -1.0, high_db: 1.5 };
        })),
        // Tête anglaise poussée, médiums chantants, un peu d'écho et de pièce.
        ("Guns N Roses Solo", build(&[Gate, Amp, Cab, Delay, Reverb], |p| {
            gate(p, -60.0, 120.0);
            amp(p, Channel::Lead, 0.6, 0.5, 0.72, 0.55, 0.5);
            delay(p, 420.0, 0.25, 0.45, 0.14);
            reverb(p, 0.45, 0.45, 0.15);
            p.output_db = -10.0;
        })),
        // Crunch bluesy, une saturation légère qui pousse l'ampli.
        ("Aerosmith", build(&[Gate, Drive, Amp, Cab, Reverb], |p| {
            gate(p, -66.0, 150.0);
            amp(p, Channel::Crunch, 0.52, 0.5, 0.62, 0.62, 0.55);
            drive(p, 0.25, 0.55, 3.0);
            reverb(p, 0.3, 0.5, 0.12);
        })),
        // Ampli poussé à fond, peu de gain au total, une grande pièce.
        ("Led Zeppelin", build(&[Gate, Amp, Cab, Reverb], |p| {
            gate(p, -75.0, 200.0);
            amp(p, Channel::Crunch, 0.5, 0.5, 0.66, 0.56, 0.5);
            reverb(p, 0.55, 0.45, 0.2);
        })),
        // Solo planant : compresseur, distorsion de pédale dans un ampli clair,
        // long écho et grande réverbe.
        ("Pink Floyd Solo", build(&[Gate, Comp, Drive, Amp, Cab, Delay, Reverb], |p| {
            gate(p, -64.0, 200.0);
            p.comp = openamp_dsp::CompParams { on: true, sustain: 0.6, attack: 0.3, level_db: 0.0 };
            drive(p, 0.72, 0.55, 2.0);
            amp(p, Channel::Clean, 0.45, 0.5, 0.55, 0.6, 0.5);
            delay(p, 480.0, 0.4, 0.4, 0.3);
            reverb(p, 0.65, 0.45, 0.25);
            p.output_db = -10.0;
        })),
        // « Brown sound » : tête très poussée, médiums ronds, un peu d'espace.
        ("Van Halen", build(&[Gate, Amp, Cab, Delay, Reverb], |p| {
            gate(p, -62.0, 100.0);
            amp(p, Channel::Lead, 0.68, 0.45, 0.6, 0.6, 0.55);
            delay(p, 350.0, 0.2, 0.45, 0.12);
            reverb(p, 0.4, 0.5, 0.18);
        })),
        // Grunge : distorsion de pédale dans un ampli peu saturé. Le chorus est
        // posé mais éteint, pour les couplets clairs ondulants.
        ("Nirvana", build(&[Gate, Drive, Amp, Cab, Chorus, Reverb], |p| {
            gate(p, -60.0, 100.0);
            drive(p, 0.85, 0.45, 3.0);
            amp(p, Channel::Crunch, 0.35, 0.55, 0.45, 0.6, 0.5);
            p.chorus = openamp_dsp::ChorusParams { on: false, rate_hz: 0.7, depth: 0.5, mix: 0.45 };
            reverb(p, 0.3, 0.5, 0.12);
        })),
        // Booster d'aigus dans un ampli en crunch, longs échos superposés.
        ("Queen Solo", build(&[Gate, Drive, Amp, Cab, Delay, Reverb], |p| {
            gate(p, -64.0, 150.0);
            drive(p, 0.3, 0.85, 6.0);
            amp(p, Channel::Crunch, 0.55, 0.4, 0.6, 0.7, 0.6);
            delay(p, 800.0, 0.35, 0.5, 0.25);
            reverb(p, 0.45, 0.5, 0.18);
            p.output_db = -10.0;
        })),
        // Clair funky, compressé et brillant.
        ("Red Hot Chili Peppers Clair", build(&[Comp, Amp, Cab, Reverb], |p| {
            p.comp = openamp_dsp::CompParams { on: true, sustain: 0.45, attack: 0.55, level_db: 0.0 };
            amp(p, Channel::Clean, 0.35, 0.45, 0.55, 0.65, 0.6);
            reverb(p, 0.35, 0.5, 0.15);
        })),
    ]
}

fn factory() -> Vec<(u32, &'static str, Preset)> {
    let mut v = vec![(1, "ACDC Rythmique", acdc(false)), (1, "ACDC Solo", acdc(true))];
    v.extend(legends().into_iter().map(|(n, p)| (2, n, p)));
    v
}

/// Installe les séries de presets d'usine pas encore proposées. Renvoie vrai
/// si les réglages ont changé.
pub fn install_factory(settings: &mut Settings) -> bool {
    let all = factory();
    let last = all.iter().map(|(v, ..)| *v).max().unwrap_or(0);
    if settings.factory >= last {
        return false;
    }
    for (version, name, preset) in all {
        if version > settings.factory && load_preset(name).is_none() {
            let _ = save_preset(name, &preset);
        }
    }
    settings.factory = last;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_presets_are_wired_to_the_output() {
        let all = factory();
        assert_eq!(all.len(), 11);
        for (_, name, p) in &all {
            assert_eq!(clean_name(name), *name, "{name} : nom de fichier invalide");
            assert!(p.params.chain.complete, "{name}");
            assert!(p.params.chain.nodes().contains(&Amp), "{name}");
            assert!(p.params.chain.nodes().contains(&Cab), "{name}");
            assert_eq!(p.params.chain, p.board.chain(), "{name}");
            // Un effet allumé doit être sur la planche.
            let on = [
                (Comp, p.params.comp.on),
                (Drive, p.params.drive.on),
                (Eq, p.params.eq.on),
                (Chorus, p.params.chorus.on),
                (Delay, p.params.delay.on),
                (Reverb, p.params.reverb.on),
            ];
            for (n, is_on) in on {
                if is_on {
                    assert!(p.params.chain.nodes().contains(&n), "{name} : {n:?} allumé mais absent");
                }
            }
            let back: Preset = serde_json::from_str(&serde_json::to_string(p).unwrap()).unwrap();
            assert_eq!(&back, p, "{name}");
        }
        let rhythm = &all[0].2;
        assert!(!rhythm.params.chain.nodes().contains(&Drive));
        assert!(all[1].2.params.drive.on);
    }
}
