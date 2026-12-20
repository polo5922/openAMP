//! Moteur temps réel d'OpenHamp. Ne dépend ni de la carte son ni de l'interface.
//!
//! Tout ce qui est appelé depuis [`Engine::process`] n'alloue pas, ne verrouille
//! pas et ne fait aucun accès disque.

pub mod amp;
pub mod convolver;
pub mod dynamics;
pub mod engine;
pub mod filters;
pub mod ir;
pub mod modulation;
pub mod oversample;
pub mod params;
pub mod reverb;
pub mod tuner;

pub use engine::{Engine, Handle, Meters};
pub use nam_rs::{Model, NamModel};
pub use params::*;

pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn lin_to_db(lin: f32) -> f32 {
    20.0 * lin.max(1e-6).log10()
}
