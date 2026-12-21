//! Ce que fait chaque appareil et chaque bouton : une seule source pour le
//! pédalier et les panneaux de description.

use eframe::egui::Color32;
use openamp_dsp::*;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// Un appareil posé sur le pédalier. Chacun existe au plus une fois.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Tuner,
    Fx(Node),
}

impl Kind {
    /// Pédales du panneau de gauche, dans l'ordre habituel d'un pédalier.
    pub const PEDALS: [Kind; 8] = [
        Kind::Tuner,
        Kind::Fx(Node::Gate),
        Kind::Fx(Node::Comp),
        Kind::Fx(Node::Drive),
        Kind::Fx(Node::Eq),
        Kind::Fx(Node::Chorus),
        Kind::Fx(Node::Delay),
        Kind::Fx(Node::Reverb),
    ];

    /// Place conseillée dans la chaîne : sert à insérer un nouvel appareil.
    pub fn rank(self) -> u8 {
        match self {
            Kind::Tuner => 0,
            Kind::Fx(n) => match n {
                Node::Gate => 1,
                Node::Comp => 2,
                Node::Drive => 3,
                Node::Amp => 4,
                Node::Cab => 5,
                Node::Eq => 6,
                Node::Chorus => 7,
                Node::Delay => 8,
                Node::Reverb => 9,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KnobStyle {
    /// Bouton noir moleté, à index blanc.
    Knurled,
    /// Bouton « tête de poulet » des amplis anciens.
    Chicken,
    /// Bouton « tête de poulet » couleur ivoire.
    Bone,
    /// Bouton crème cannelé.
    Cream,
    /// Bouton noir à jupe et capuchon d'aluminium.
    SilverTop,
    /// Bouton noir à capuchon doré.
    GoldTop,
    /// Bouton chromé.
    Chrome,
    /// Volant d'acier cranté, cerclé de rouge.
    Forge,
}

impl KnobStyle {
    pub const ALL: [KnobStyle; 8] = [
        KnobStyle::Knurled,
        KnobStyle::Chicken,
        KnobStyle::Bone,
        KnobStyle::Cream,
        KnobStyle::SilverTop,
        KnobStyle::GoldTop,
        KnobStyle::Chrome,
        KnobStyle::Forge,
    ];
}

pub struct Look {
    /// Nom imprimé sur l'appareil.
    pub name: &'static str,
    /// Type d'effet, en petites capitales.
    pub label: &'static str,
    /// Encre des graduations et des petits textes.
    pub ink: Color32,
    /// Couleur du voyant allumé.
    pub lamp: Color32,
    pub knob: KnobStyle,
    /// Ce que fait l'appareil, en deux ou trois phrases.
    pub summary: &'static str,
    /// Quand s'en servir.
    pub tip: &'static str,
}

pub fn look(kind: Kind) -> Look {
    let dark = Color32::from_rgb(20, 20, 22);
    let light = Color32::from_rgb(240, 236, 226);
    match kind {
        Kind::Tuner => Look {
            name: "Tuner",
            label: "ACCORDEUR",
            ink: light,
            lamp: Color32::from_rgb(70, 170, 255),
            knob: KnobStyle::Knurled,
            summary: "Affiche la note jouée et la corde la plus proche (E A D G B E). \
                      Pédale allumée, la sortie est coupée pour accorder en silence.",
            tip: "Écoute toujours la guitare directe, où qu'il soit dans la chaîne. \
                  Clic droit pour régler le La de référence.",
        },
        Kind::Fx(Node::Gate) => Look {
            name: "Noise Gate",
            label: "ANTI-SOUFFLE",
            ink: light,
            lamp: Color32::from_rgb(255, 60, 36),
            knob: KnobStyle::Chrome,
            summary: "Ferme le passage quand tu ne joues pas : le souffle et le bourdonnement \
                      des micros disparaissent entre les phrases.",
            tip: "En tête de chaîne, avant la saturation, qui amplifie aussi le bruit.",
        },
        Kind::Fx(Node::Comp) => Look {
            name: "Compressor",
            label: "COMPRESSEUR",
            ink: light,
            lamp: Color32::from_rgb(255, 60, 36),
            knob: KnobStyle::SilverTop,
            summary: "Rapproche les notes fortes et les notes douces. Le son devient plus égal, \
                      les notes tiennent plus longtemps.",
            tip: "Idéal en son clair, en funk ou en country, avant la saturation.",
        },
        Kind::Fx(Node::Drive) => Look {
            name: "Overdrive",
            label: "SATURATION",
            ink: Color32::from_rgb(255, 226, 170),
            lamp: Color32::from_rgb(255, 120, 20),
            knob: KnobStyle::Bone,
            summary: "Écrête doucement le signal, comme un ampli à lampes poussé : du grain, \
                      des médiums en avant, plus de sustain.",
            tip: "Gain bas et niveau haut, devant un ampli crunch, pour pousser les solos.",
        },
        Kind::Fx(Node::Eq) => Look {
            name: "Equalizer",
            label: "ÉGALISEUR",
            ink: dark,
            lamp: Color32::from_rgb(255, 60, 36),
            knob: KnobStyle::Knurled,
            summary: "Quatre bandes pour sculpter le son : retirer la boue des graves, \
                      creuser ou pousser les médiums, adoucir ou faire briller les aigus.",
            tip: "Après l'ampli et le baffle pour corriger le son final.",
        },
        Kind::Fx(Node::Chorus) => Look {
            name: "Chorus",
            label: "MODULATION",
            ink: Color32::from_rgb(255, 244, 208),
            lamp: Color32::from_rgb(255, 90, 150),
            knob: KnobStyle::Cream,
            summary: "Double le son avec une copie légèrement désaccordée qui ondule : \
                      un son large, scintillant et stéréo.",
            tip: "Superbe en arpèges clairs. Discret sur un son saturé.",
        },
        Kind::Fx(Node::Delay) => Look {
            name: "Delay",
            label: "ÉCHO",
            ink: Color32::from_rgb(74, 34, 20),
            lamp: Color32::from_rgb(255, 176, 50),
            knob: KnobStyle::Chicken,
            summary: "Répète ce que tu joues après un court instant. Les répétitions s'assombrissent \
                      comme sur un écho à bande.",
            tip: "Après l'ampli, pour que les répétitions restent nettes.",
        },
        Kind::Fx(Node::Reverb) => Look {
            name: "Reverb",
            label: "RÉVERBÉRATION",
            ink: light,
            lamp: Color32::from_rgb(190, 90, 255),
            knob: KnobStyle::SilverTop,
            summary: "Place la guitare dans une pièce : de la petite salle au grand hall. \
                      Donne de l'air et de la profondeur.",
            tip: "En fin de chaîne, juste avant la sortie.",
        },
        Kind::Fx(Node::Cab) => Look {
            name: "Cabinet 2×12",
            label: "BAFFLE",
            ink: light,
            lamp: Color32::from_rgb(255, 60, 36),
            knob: KnobStyle::Chicken,
            summary: "Le haut-parleur et son caisson : il retire les aigus agressifs de l'ampli \
                      et donne le corps du son. Accepte une réponse impulsionnelle (.wav).",
            tip: "Juste après l'ampli. À éteindre si la capture NAM contient déjà son baffle.",
        },
        Kind::Fx(Node::Amp) => Look {
            name: "Amp",
            label: "AMPLI",
            ink: light,
            lamp: Color32::from_rgb(255, 60, 36),
            knob: KnobStyle::Chicken,
            summary: "Le cœur du son : préampli, égalisation et étage de puissance.",
            tip: "Choisis le modèle dans le panneau de droite.",
        },
    }
}

/// Un bouton relié à un réglage.
pub struct Knob<'a> {
    pub label: &'static str,
    pub desc: &'static str,
    pub value: &'a mut f32,
    pub range: RangeInclusive<f32>,
    pub default: f32,
    pub fmt: fn(f32) -> String,
}

fn k<'a>(
    label: &'static str,
    desc: &'static str,
    value: &'a mut f32,
    range: RangeInclusive<f32>,
    default: f32,
    fmt: fn(f32) -> String,
) -> Knob<'a> {
    Knob { label, desc, value, range, default, fmt }
}

fn ten(v: f32) -> String {
    format!("{:.1}", v * 10.0)
}
fn db(v: f32) -> String {
    format!("{v:+.1} dB")
}
fn k10<'a>(label: &'static str, desc: &'static str, value: &'a mut f32, default: f32) -> Knob<'a> {
    k(label, desc, value, 0.0..=1.0, default, ten)
}
fn kdb<'a>(label: &'static str, desc: &'static str, value: &'a mut f32, r: f32) -> Knob<'a> {
    k(label, desc, value, -r..=r, 0.0, db)
}

/// Boutons d'un appareil, dans l'ordre où ils sont imprimés.
pub fn knobs(kind: Kind, p: &mut Params) -> Vec<Knob<'_>> {
    let d = Params::default();
    match kind {
        Kind::Tuner => vec![],
        Kind::Fx(n) => match n {
            Node::Gate => {
                let g = &mut p.gate;
                vec![
                    k("Seuil", "Niveau sous lequel le son est coupé. Monte-le jusqu'à ce que le souffle \
                               disparaisse, sans couper la fin des notes.",
                      &mut g.threshold_db, -90.0..=-20.0, d.gate.threshold_db, |v| format!("{v:.0} dB")),
                    k("Relâche", "Temps de fermeture une fois sous le seuil. Court : coupure nette pour le \
                                  métal. Long : fin de note naturelle.",
                      &mut g.release_ms, 20.0..=500.0, d.gate.release_ms, |v| format!("{v:.0} ms")),
                ]
            }
            Node::Comp => {
                let c = &mut p.comp;
                vec![
                    k10("Sustain", "Force de la compression. Plus haut, les notes tiennent plus longtemps \
                                    et le volume devient plus égal.", &mut c.sustain, d.comp.sustain),
                    k10("Attaque", "Vitesse de réaction. Lente : l'attaque du médiator passe avant d'être \
                                    tassée, pour garder du mordant.", &mut c.attack, d.comp.attack),
                    kdb("Niveau", "Volume de sortie de la pédale, pour compenser la compression.",
                        &mut c.level_db, 12.0),
                ]
            }
            Node::Drive => {
                let x = &mut p.drive;
                vec![
                    k10("Gain", "Quantité de saturation : du léger grain au son bien poussé.",
                        &mut x.drive, d.drive.drive),
                    k10("Tonalité", "Vers la gauche plus sombre et rond, vers la droite plus brillant \
                                     et tranchant.", &mut x.tone, d.drive.tone),
                    kdb("Niveau", "Volume de sortie. Au-dessus de 0, la pédale pousse l'ampli et \
                                   le fait saturer davantage.", &mut x.level_db, 12.0),
                ]
            }
            Node::Eq => {
                let e = &mut p.eq;
                vec![
                    kdb("110 Hz", "Graves : l'assise et le poids. Baisse-les si le son est boueux.",
                        &mut e.low_db, 12.0),
                    kdb("400 Hz", "Bas-médiums : la chaleur, et le côté « carton » s'il y en a trop.",
                        &mut e.low_mid_db, 12.0),
                    kdb("1,6 kHz", "Haut-médiums : la présence dans un mix. Monte-les pour percer.",
                        &mut e.high_mid_db, 12.0),
                    kdb("4,5 kHz", "Aigus : la brillance et l'attaque. Baisse-les si le son pique.",
                        &mut e.high_db, 12.0),
                ]
            }
            Node::Chorus => {
                let c = &mut p.chorus;
                vec![
                    k("Vitesse", "Rapidité de l'ondulation. Lente : ample et douce. Rapide : proche \
                                  d'un vibrato.",
                      &mut c.rate_hz, 0.1..=5.0, d.chorus.rate_hz, |v| format!("{v:.2} Hz")),
                    k10("Profondeur", "Amplitude du désaccord. Plus haut, l'effet est plus marqué.",
                        &mut c.depth, d.chorus.depth),
                    k10("Mélange", "Part de son modulé par rapport au son direct.", &mut c.mix, d.chorus.mix),
                ]
            }
            Node::Delay => {
                let x = &mut p.delay;
                vec![
                    k("Temps", "Délai entre la note et sa répétition : court pour épaissir, long pour \
                                des échos d'ambiance.",
                      &mut x.time_ms, 20.0..=1500.0, d.delay.time_ms, |v| format!("{v:.0} ms")),
                    k("Répét.", "Nombre de répétitions. Tout en haut, l'écho s'entretient presque \
                                 sans fin.",
                      &mut x.feedback, 0.0..=0.95, d.delay.feedback, |v| format!("{:.0} %", v * 100.0)),
                    k10("Tonalité", "Couleur des répétitions : sombre comme une bande ou claire comme \
                                     un numérique.", &mut x.tone, d.delay.tone),
                    k10("Mélange", "Volume des échos par rapport au son direct.", &mut x.mix, d.delay.mix),
                ]
            }
            Node::Reverb => {
                let r = &mut p.reverb;
                vec![
                    k10("Durée", "Taille de la pièce : de la petite salle à la cathédrale.",
                        &mut r.decay, d.reverb.decay),
                    k10("Tonalité", "Sombre et feutrée ou claire et scintillante.", &mut r.tone, d.reverb.tone),
                    k10("Mélange", "Quantité de réverbération ajoutée au son direct.", &mut r.mix, d.reverb.mix),
                ]
            }
            Node::Cab => vec![kdb(
                "Niveau",
                "Volume du baffle, pour équilibrer une réponse impulsionnelle trop forte ou trop faible.",
                &mut p.cab.level_db,
                24.0,
            )],
            Node::Amp => amp_knobs(p),
        },
    }
}

fn amp_knobs(p: &mut Params) -> Vec<Knob<'_>> {
    let d = AmpParams::default();
    let a = &mut p.amp;
    let input = kdb("Entrée", "Niveau envoyé dans l'ampli. Plus haut, il sature plus tôt, comme \
                              une guitare aux micros puissants.", &mut a.input_db, 24.0);
    if a.source == AmpSource::Nam {
        let output = kdb("Sortie", "Volume à la sortie de la capture.", &mut a.output_db, 24.0);
        return vec![input, output];
    }
    vec![
        input,
        k10("Gain", "Saturation du préampli : clair en bas, crunch au milieu, saturé en haut.",
            &mut a.gain, d.gain),
        k10("Graves", "Le poids et l'assise du son.", &mut a.bass, d.bass),
        k10("Médiums", "Le cœur du son de guitare : creusés pour un son moderne, poussés pour \
                        percer dans un groupe.", &mut a.mid, d.mid),
        k10("Aigus", "La brillance et la définition des notes.", &mut a.treble, d.treble),
        k10("Présence", "L'extrême aigu de l'étage de puissance : de l'air et du mordant.",
            &mut a.presence, d.presence),
        k10("Master", "Volume général de l'ampli. Haut, l'étage de puissance sature aussi.",
            &mut a.master, d.master),
        kdb("Sortie", "Volume à la sortie de l'ampli, sans changer sa saturation.", &mut a.output_db, 24.0),
    ]
}

/// L'interrupteur d'un appareil, s'il en a un.
pub fn switch(kind: Kind, p: &mut Params) -> Option<&mut bool> {
    match kind {
        Kind::Tuner => Some(&mut p.tuner),
        Kind::Fx(n) => match n {
            Node::Gate => Some(&mut p.gate.on),
            Node::Comp => Some(&mut p.comp.on),
            Node::Drive => Some(&mut p.drive.on),
            Node::Eq => Some(&mut p.eq.on),
            Node::Chorus => Some(&mut p.chorus.on),
            Node::Delay => Some(&mut p.delay.on),
            Node::Reverb => Some(&mut p.reverb.on),
            Node::Cab => Some(&mut p.cab.on),
            Node::Amp => None,
        },
    }
}

/// Les modèles d'ampli proposés à droite.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AmpModel {
    Builtin(Channel),
    Nam,
}

pub struct AmpLook {
    pub name: &'static str,
    pub style: &'static str,
    pub sound: &'static str,
    pub for_what: &'static str,
    /// Encre imprimée sur la façade.
    pub ink: Color32,
    pub lamp: Color32,
    pub knob: KnobStyle,
}

pub const AMPS: [AmpModel; 4] = [
    AmpModel::Builtin(Channel::Clean),
    AmpModel::Builtin(Channel::Crunch),
    AmpModel::Builtin(Channel::Lead),
    AmpModel::Nam,
];

pub fn amp_look(model: AmpModel) -> AmpLook {
    match model {
        AmpModel::Builtin(Channel::Clean) => AmpLook {
            name: "Azur 65",
            style: "Clair à l'américaine",
            sound: "Clair, ample et cristallin, avec des graves fermes et des aigus qui brillent. \
                    Reste propre très haut ; ne casse qu'en poussant le gain à fond.",
            for_what: "Funk, pop, jazz, arpèges, et comme base pour les pédales de saturation.",
            ink: Color32::from_rgb(236, 238, 242),
            lamp: Color32::from_rgb(60, 140, 255),
            knob: KnobStyle::SilverTop,
        },
        AmpModel::Builtin(Channel::Crunch) => AmpLook {
            name: "Tamise 50",
            style: "Crunch à l'anglaise",
            sound: "Médiums en avant, attaque qui gronde, saturation qui suit le jeu : doux, \
                    c'est presque clair ; en attaquant, ça rugit.",
            for_what: "Rock classique, blues-rock, rythmiques en accords ouverts.",
            ink: Color32::from_rgb(40, 24, 8),
            lamp: Color32::from_rgb(255, 50, 30),
            knob: KnobStyle::GoldTop,
        },
        AmpModel::Builtin(Channel::Lead) => AmpLook {
            name: "Volcan 100",
            style: "Lead haut gain",
            sound: "Saturation épaisse et serrée, graves tendus, sustain infini. \
                    Les médiums se règlent pour un son creusé ou chantant.",
            for_what: "Hard rock, métal, solos. À utiliser avec le noise gate.",
            ink: Color32::from_rgb(255, 196, 170),
            lamp: Color32::from_rgb(255, 90, 20),
            knob: KnobStyle::Forge,
        },
        AmpModel::Nam => AmpLook {
            name: "Capture NAM",
            style: "Ampli réel capturé",
            sound: "Charge un fichier Neural Amp Modeler : la copie fidèle d'un vrai ampli ou \
                    d'une pédale, réalisée par apprentissage. Le son dépend de la capture.",
            for_what: "Retrouver un ampli précis. Des milliers de captures gratuites existent.",
            ink: Color32::from_rgb(214, 244, 238),
            lamp: Color32::from_rgb(60, 240, 210),
            knob: KnobStyle::Chrome,
        },
    }
}

pub fn current_amp(p: &Params) -> AmpModel {
    match p.amp.source {
        AmpSource::Nam => AmpModel::Nam,
        _ => AmpModel::Builtin(p.amp.channel),
    }
}
