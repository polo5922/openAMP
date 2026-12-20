use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AmpSource {
    /// Ampli modélisé, entièrement réglable.
    Builtin,
    /// Capture Neural Amp Modeler.
    Nam,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    Clean,
    Crunch,
    Lead,
}

macro_rules! params {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $field:ident : $ty:ty = $def:expr),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name { $($(#[$fm])* pub $field: $ty),* }
        impl Default for $name {
            fn default() -> Self { Self { $($field: $def),* } }
        }
    )*};
}

// Les boutons sans unité vont de 0 à 1 ; les niveaux sont en dB.
params! {
    Params {
        input_db: f32 = 0.0,
        output_db: f32 = -12.0,
        /// Coupe la sortie pendant l'accordage.
        tuner: bool = false,
        gate: GateParams = GateParams::default(),
        comp: CompParams = CompParams::default(),
        drive: DriveParams = DriveParams::default(),
        amp: AmpParams = AmpParams::default(),
        cab: CabParams = CabParams::default(),
        eq: EqParams = EqParams::default(),
        chorus: ChorusParams = ChorusParams::default(),
        delay: DelayParams = DelayParams::default(),
        reverb: ReverbParams = ReverbParams::default(),
    }
    GateParams { on: bool = true, threshold_db: f32 = -62.0, release_ms: f32 = 120.0 }
    CompParams { on: bool = false, sustain: f32 = 0.4, attack: f32 = 0.3, level_db: f32 = 0.0 }
    DriveParams { on: bool = false, drive: f32 = 0.35, tone: f32 = 0.5, level_db: f32 = 0.0 }
    AmpParams {
        source: AmpSource = AmpSource::Builtin,
        channel: Channel = Channel::Crunch,
        gain: f32 = 0.5,
        bass: f32 = 0.5,
        mid: f32 = 0.5,
        treble: f32 = 0.6,
        presence: f32 = 0.5,
        master: f32 = 0.4,
        nam_input_db: f32 = 0.0,
        nam_output_db: f32 = 0.0,
    }
    CabParams { on: bool = true, level_db: f32 = 0.0 }
    EqParams {
        on: bool = false,
        low_db: f32 = 0.0,
        low_mid_db: f32 = 0.0,
        high_mid_db: f32 = 0.0,
        high_db: f32 = 0.0,
    }
    ChorusParams { on: bool = false, rate_hz: f32 = 0.8, depth: f32 = 0.4, mix: f32 = 0.5 }
    DelayParams { on: bool = false, time_ms: f32 = 380.0, feedback: f32 = 0.35, tone: f32 = 0.5, mix: f32 = 0.25 }
    ReverbParams { on: bool = true, decay: f32 = 0.4, tone: f32 = 0.5, mix: f32 = 0.15 }
}
