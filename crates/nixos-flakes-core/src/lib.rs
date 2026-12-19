//! Logique métier partagée entre la CLI et le démon.
//!
//! Tout est synchrone. Les commandes longues prennent un callback
//! `&mut dyn FnMut(&str)` qui reçoit chaque ligne de sortie (stdout et stderr
//! fusionnés). Voir `docs/ARCHITECTURE.md` et `GLOSSARY.md`.

pub mod cancel;
pub mod closure_diff;
pub mod config;
pub mod daemon;
pub mod dashboard;
pub mod error;
mod fsutil;
pub mod generations;
pub mod git;
pub mod helper;
pub mod icon;
pub mod jobs;
pub mod lock;
pub mod nix;
pub mod nixconf;
pub mod nixlog;
pub mod notify;
mod proc;
pub mod repo_lock;
pub mod scan;
pub mod status;
pub mod token;
pub mod upgrade;
pub mod waybar;

pub use error::{Error, Result};

#[cfg(test)]
mod testutil;
