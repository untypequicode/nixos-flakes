//! Progression d'une construction à partir des lignes `@nix {…}` de
//! `nix build --log-format internal-json` (transmises telles quelles par l'assistant privilégié).
//!
//! Seules deux activités globales du « worker » de nix comptent : les constructions
//! (`actBuilds`, type 104) et les substitutions, c'est-à-dire les téléchargements depuis un cache
//! (`actCopyPaths`, type 103). Leurs résultats `Progress` (type 105) portent
//! `[fait, attendu, en cours, échoués]`. Les constructions individuelles (`actBuild`, type 105)
//! donnent le nom de la dérivation en cours et sa phase (`SetPhase`, résultat 104).

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;

const ACT_COPY_PATHS: u64 = 103;
const ACT_BUILDS: u64 = 104;
const ACT_BUILD: u64 = 105;
const RES_SET_PHASE: u64 = 104;
const RES_PROGRESS: u64 = 105;

/// Compteurs `fait / attendu` d'une activité.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counter {
    pub done: u64,
    pub expected: u64,
    pub running: u64,
    pub failed: u64,
}

/// État de progression d'une construction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BuildProgress {
    /// Dérivations construites localement.
    pub builds: Counter,
    /// Chemins téléchargés depuis un cache binaire.
    pub downloads: Counter,
    /// Nom de la dernière dérivation dont la construction a commencé (sans hash ni `.drv`).
    pub current: Option<String>,
    /// Phase de cette construction (`buildPhase`, `installPhase`…), si nix l'annonce.
    pub phase: Option<String>,
    #[serde(skip)]
    kinds: HashMap<u64, u64>,
    #[serde(skip)]
    current_id: Option<u64>,
}

/// Nom lisible d'un chemin du store : `/nix/store/<hash>-nom-1.0.drv` → `nom-1.0`.
pub fn store_name(path: &str) -> String {
    let base = path.rsplit('/').next().unwrap_or(path);
    let base = base.strip_suffix(".drv").unwrap_or(base);
    match base.split_once('-') {
        Some((hash, rest)) if hash.len() == 32 => rest.to_string(),
        _ => base.to_string(),
    }
}

fn counter(fields: &[Value]) -> Option<Counter> {
    let n = |i: usize| fields.get(i).and_then(Value::as_u64);
    Some(Counter {
        done: n(0)?,
        expected: n(1)?,
        running: n(2).unwrap_or(0),
        failed: n(3).unwrap_or(0),
    })
}

impl BuildProgress {
    /// Prend en compte une ligne ; vrai si l'état visible a changé. Les autres lignes (texte,
    /// JSON invalide, activités sans intérêt) sont ignorées.
    pub fn feed(&mut self, line: &str) -> bool {
        let Some(json) = line.strip_prefix("@nix ") else {
            return false;
        };
        let Ok(v) = serde_json::from_str::<Value>(json) else {
            return false;
        };
        let id = v.get("id").and_then(Value::as_u64);
        let ty = v.get("type").and_then(Value::as_u64);
        let fields = v
            .get("fields")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        match (v.get("action").and_then(Value::as_str), id, ty) {
            (Some("start"), Some(id), Some(ty)) => {
                self.kinds.insert(id, ty);
                if ty == ACT_BUILD {
                    let name = fields.first().and_then(Value::as_str).map(store_name);
                    self.current = name;
                    self.current_id = Some(id);
                    self.phase = None;
                    return true;
                }
                false
            }
            (Some("stop"), Some(id), _) => {
                self.kinds.remove(&id);
                false
            }
            (Some("result"), Some(id), Some(RES_PROGRESS)) => {
                let target = match self.kinds.get(&id) {
                    Some(&ACT_BUILDS) => &mut self.builds,
                    Some(&ACT_COPY_PATHS) => &mut self.downloads,
                    _ => return false,
                };
                match counter(fields) {
                    Some(c) if c != *target => {
                        *target = c;
                        true
                    }
                    _ => false,
                }
            }
            (Some("result"), Some(id), Some(RES_SET_PHASE)) if self.current_id == Some(id) => {
                let phase = fields.first().and_then(Value::as_str).map(str::to_string);
                let changed = phase != self.phase;
                self.phase = phase;
                changed
            }
            _ => false,
        }
    }

    /// Avancement global (0 à 100) : constructions et téléchargements confondus ; `None` tant
    /// que rien n'est attendu.
    pub fn percent(&self) -> Option<u8> {
        let expected = self.builds.expected + self.downloads.expected;
        if expected == 0 {
            return None;
        }
        let done = (self.builds.done + self.downloads.done).min(expected);
        u8::try_from(done * 100 / expected).ok()
    }

    /// Résumé lisible : « 3/4 constructions · 5/5 téléchargements ».
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.builds.expected > 0 {
            parts.push(format!(
                "{}/{} constructions",
                self.builds.done, self.builds.expected
            ));
        }
        if self.downloads.expected > 0 {
            parts.push(format!(
                "{}/{} téléchargements",
                self.downloads.done, self.downloads.expected
            ));
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_all(text: &str) -> (BuildProgress, usize) {
        let mut p = BuildProgress::default();
        let changes = text.lines().filter(|l| p.feed(l)).count();
        (p, changes)
    }

    #[test]
    fn real_build_fixture() {
        let (p, changes) = feed_all(include_str!("../fixtures/nix-build-internal-json.log"));
        assert!(changes > 3);
        assert_eq!(
            p.builds,
            Counter {
                done: 3,
                expected: 4,
                running: 0,
                failed: 0
            }
        );
        assert_eq!(p.downloads.expected, 0);
        assert_eq!(p.current.as_deref(), Some("nf-fixture-top-1797625698"));
        assert_eq!(p.percent(), Some(75));
        assert_eq!(p.summary(), "3/4 constructions");
    }

    #[test]
    fn substitutions_phase_and_garbage() {
        let (p, _) = feed_all(include_str!("../fixtures/nix-substitute-internal-json.log"));
        assert_eq!((p.downloads.done, p.downloads.expected), (5, 5));
        assert_eq!(
            (p.builds.done, p.builds.expected, p.builds.running),
            (1, 2, 1)
        );
        assert_eq!(p.current.as_deref(), Some("nixos-system-laptop-25.11"));
        assert_eq!(p.phase.as_deref(), Some("installPhase"));
        assert_eq!(p.percent(), Some(85));
        assert_eq!(p.summary(), "1/2 constructions · 5/5 téléchargements");
    }

    #[test]
    fn nothing_expected_has_no_percent() {
        let p = BuildProgress::default();
        assert_eq!(p.percent(), None);
        assert_eq!(p.summary(), "");
        assert_eq!(store_name("/nix/store/court-nom"), "court-nom");
    }
}
