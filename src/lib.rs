//! Solver for 1v1 Argentine truco, without flor.
pub mod advisor;
pub mod cards;
pub mod cfr;
pub mod classes;
pub mod endgame;
pub mod engine;
pub mod envido;
pub mod first_trick;
pub mod games;
pub mod gate;
pub mod public;
pub mod response;
pub mod rows;
pub mod sweep;
#[cfg(target_arch = "wasm32")]
mod wasm;
