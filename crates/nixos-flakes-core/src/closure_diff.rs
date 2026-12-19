//! Comparaison de deux générations : `nix store diff-closures`, lancé en utilisateur, analysé
//! en lignes structurées.
//!
//! Format d'une ligne (nix) : `nom: <versions avant> → <versions après>, <taille>`, chacune des
//! deux parties étant facultative. Les versions sont séparées par `, ` ; `∅` = paquet absent,
//! `ε` = version vide. La taille est `-5.7 MiB`, `23.4 MiB` (nix récent, unités binaires) ou
//! `+12.5 KiB` (nix ancien). Les séquences de couleur ANSI sont retirées.

use crate::error::{Error, Result};
use serde::Serialize;
use std::path::Path;
use std::time::Duration;

/// Nature d'un changement entre deux générations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Paquet apparu (`∅ → …`).
    Added,
    /// Paquet disparu (`… → ∅`).
    Removed,
    /// Versions changées.
    Changed,
    /// Seule la taille a changé.
    Size,
}

/// Une ligne de `nix store diff-closures`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClosureChange {
    pub name: String,
    /// Versions avant (vide si le paquet était absent ; `""` pour une version vide `ε`).
    pub old_versions: Vec<String>,
    /// Versions après.
    pub new_versions: Vec<String>,
    /// Variation de taille en octets (arrondie), si nix l'indique.
    pub size_delta_bytes: Option<i64>,
    pub kind: ChangeKind,
}

fn strip_ansi(s: &str) -> String {
    crate::helper::sanitize_line(s)
}

/// `-5.7 MiB`, `23.4 MiB`, `+12.5 KiB`, `512 B` → octets.
fn parse_size(s: &str) -> Option<i64> {
    let (num, unit) = s.trim().split_once(' ')?;
    let factor: f64 = match unit {
        "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let n: f64 = num.trim_start_matches('+').parse().ok()?;
    #[allow(clippy::cast_possible_truncation)]
    Some((n * factor).round() as i64)
}

fn versions(s: &str) -> Vec<String> {
    match s.trim() {
        "∅" => Vec::new(),
        v => v
            .split(", ")
            .map(|x| {
                if x == "ε" {
                    String::new()
                } else {
                    x.to_string()
                }
            })
            .collect(),
    }
}

/// Analyse une ligne ; `None` si elle ne suit pas le format.
pub fn parse_line(line: &str) -> Option<ClosureChange> {
    let line = strip_ansi(line);
    let (name, rest) = line.split_once(": ")?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let rest = rest.trim();
    // La taille est la dernière partie `, …` si elle s'analyse comme telle.
    let (body, size) = match rest.rsplit_once(", ") {
        Some((b, s)) if parse_size(s).is_some() => (Some(b), parse_size(s)),
        _ if parse_size(rest).is_some() => (None, parse_size(rest)),
        _ => (Some(rest), None),
    };
    let (old, new) = match body {
        Some(b) => {
            let (o, n) = b.split_once(" → ")?;
            (Some(versions(o)), Some(versions(n)))
        }
        None => (None, None),
    };
    let kind = match (&old, &new) {
        (None, _) | (_, None) => ChangeKind::Size,
        (Some(o), Some(_)) if o.is_empty() => ChangeKind::Added,
        (Some(_), Some(n)) if n.is_empty() => ChangeKind::Removed,
        _ => ChangeKind::Changed,
    };
    if kind == ChangeKind::Size && size.is_none() {
        return None;
    }
    Some(ClosureChange {
        name: name.to_string(),
        old_versions: old.unwrap_or_default(),
        new_versions: new.unwrap_or_default(),
        size_delta_bytes: size,
        kind,
    })
}

/// Analyse toute la sortie (lignes non reconnues ignorées).
pub fn parse(text: &str) -> Vec<ClosureChange> {
    text.lines().filter_map(parse_line).collect()
}

/// Délai maximal de `nix store diff-closures`.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Compare les générations `from` et `to` du profil système (en utilisateur, lecture seule).
pub fn diff_generations(from: u32, to: u32) -> Result<Vec<ClosureChange>> {
    let profiles = Path::new(crate::generations::PROFILES_DIR);
    let a = crate::generations::link_path(profiles, from);
    let b = crate::generations::link_path(profiles, to);
    for p in [&a, &b] {
        if std::fs::symlink_metadata(p).is_err() {
            return Err(Error::Config(format!(
                "la génération {} n'existe pas",
                p.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            )));
        }
    }
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    let out = crate::proc::output_timeout(
        "nix",
        &[
            "--extra-experimental-features",
            "nix-command",
            "store",
            "diff-closures",
            &a,
            &b,
        ],
        None,
        &[],
        TIMEOUT,
    )?;
    if !out.status.success() {
        return Err(Error::Command {
            program: "nix".into(),
            status: out.status.to_string(),
            tail: String::from_utf8_lossy(&out.stderr).trim().to_string(),
        });
    }
    Ok(parse(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_fixture() {
        let text = include_str!("../fixtures/diff-closures.txt");
        let rows = parse(text);
        assert_eq!(rows.len(), text.lines().count());
        let get = |n: &str| rows.iter().find(|r| r.name == n).unwrap();

        let x = get("X11");
        assert_eq!(x.kind, ChangeKind::Removed);
        assert_eq!(x.old_versions, [""]);
        assert_eq!(x.size_delta_bytes, Some(-5_976_883));

        let a = get("a");
        assert_eq!((a.kind, a.size_delta_bytes), (ChangeKind::Added, None));
        assert_eq!(a.new_versions, [""]);

        let acl = get("acl");
        assert_eq!(acl.kind, ChangeKind::Size);
        assert!(acl.old_versions.is_empty() && acl.new_versions.is_empty());
        assert_eq!(acl.size_delta_bytes, Some(-548_762));

        let age = get("age");
        assert_eq!(age.kind, ChangeKind::Added);
        assert_eq!(age.new_versions, ["1.4.0"]);
        assert!(age.size_delta_bytes.unwrap() > 0);

        let hub = get("antigravity-hub");
        assert_eq!(hub.kind, ChangeKind::Changed);
        assert_eq!(
            (hub.old_versions.as_slice(), hub.new_versions.as_slice()),
            (&["2.38.0".to_string()][..], &["2.32.1".to_string()][..])
        );

        let aws = get("aws-lc");
        assert_eq!(aws.old_versions, ["5.11.0", "5.14.0"]);
        assert_eq!(aws.kind, ChangeKind::Removed);

        assert_eq!(get("google-fonts").size_delta_bytes, Some(-2_469_606_195));
        assert_eq!(get("zlib-ancien").size_delta_bytes, Some(12_800));
        let old = get("format-ancien");
        assert_eq!(
            (old.kind, old.size_delta_bytes),
            (ChangeKind::Changed, Some(-8192))
        );
    }

    #[test]
    fn garbage_is_ignored() {
        assert_eq!(parse_line("pas de deux-points"), None);
        assert_eq!(parse_line(": 1.0 → 2.0"), None);
        assert_eq!(parse_line("nom: n'importe quoi"), None);
        assert_eq!(parse_size("3 parsecs"), None);
    }
}
