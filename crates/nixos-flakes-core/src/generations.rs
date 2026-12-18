//! Générations du système (lecture seule) et choix des générations supprimables.
//!
//! Les générations sont les liens `/nix/var/nix/profiles/system-<N>-link`. La sélection des
//! générations à supprimer ([`deletable`]) est une fonction pure, partagée avec l'assistant
//! privilégié : elle ne retient jamais la génération active ni celle du démarrage.

use crate::error::{Error, Result};
use crate::helper::CleanPolicy;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Dossier des profils Nix.
pub const PROFILES_DIR: &str = "/nix/var/nix/profiles";
/// Lien vers le système démarré.
pub const BOOTED_SYSTEM: &str = "/run/booted-system";
/// Nom du profil système.
pub const SYSTEM_PROFILE: &str = "system";

/// Une génération du système.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Generation {
    pub number: u32,
    /// Chemin du store (cible résolue du lien).
    pub path: PathBuf,
    /// Date de création (mtime du lien), Unix en secondes.
    pub date: i64,
    pub nixos_version: Option<String>,
    pub kernel_version: Option<String>,
    /// Génération active du profil.
    pub current: bool,
    /// Génération du démarrage en cours.
    pub booted: bool,
}

/// Numéro d'un nom de lien `system-<N>-link`.
pub fn link_number(name: &str) -> Option<u32> {
    let n = name.strip_prefix("system-")?.strip_suffix("-link")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .then(|| n.parse().ok())
        .flatten()
}

/// Chemin du lien de la génération `n` dans `profiles`.
pub fn link_path(profiles: &Path, n: u32) -> PathBuf {
    profiles.join(format!("{SYSTEM_PROFILE}-{n}-link"))
}

/// Numéro de la génération active (`<profiles>/system` → `system-<N>-link`).
pub fn current_number(profiles: &Path) -> Option<u32> {
    let target = std::fs::read_link(profiles.join(SYSTEM_PROFILE)).ok()?;
    link_number(&target.file_name()?.to_string_lossy())
}

/// Version du noyau : `kernel-modules/lib/modules/<version>`, sinon le nom de la cible de `kernel`.
fn kernel_version(system: &Path) -> Option<String> {
    if let Ok(rd) = std::fs::read_dir(system.join("kernel-modules/lib/modules")) {
        let mut names: Vec<String> = rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        if let Some(n) = names.into_iter().next() {
            return Some(n);
        }
    }
    // /nix/store/<hash>-linux-6.1.2/bzImage
    let target = std::fs::read_link(system.join("kernel")).ok()?;
    let dir = target.parent()?.file_name()?.to_string_lossy().into_owned();
    let name = dir.split_once('-').map_or(dir.as_str(), |(_, n)| n);
    let v = name.strip_prefix("linux-").unwrap_or(name);
    (!v.is_empty()).then(|| v.to_string())
}

/// Liste les générations de `profiles` (triées par numéro) ; `booted` : lien du système démarré.
pub fn list_in(profiles: &Path, booted: &Path) -> Result<Vec<Generation>> {
    use std::os::unix::fs::MetadataExt;
    let current = current_number(profiles);
    let booted = booted.canonicalize().ok();
    let rd = std::fs::read_dir(profiles).map_err(|e| Error::io(profiles, e))?;
    let mut v = Vec::new();
    for e in rd.flatten() {
        let Some(number) = link_number(&e.file_name().to_string_lossy()) else {
            continue;
        };
        let link = e.path();
        let Ok(meta) = std::fs::symlink_metadata(&link) else {
            continue;
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        let path = link
            .canonicalize()
            .unwrap_or_else(|_| std::fs::read_link(&link).unwrap_or_else(|_| link.clone()));
        let nixos_version = std::fs::read_to_string(path.join("nixos-version"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        v.push(Generation {
            number,
            kernel_version: kernel_version(&path),
            booted: booted.as_deref() == Some(path.as_path()),
            path,
            date: meta.mtime(),
            nixos_version,
            current: current == Some(number),
        });
    }
    v.sort_by_key(|g| g.number);
    Ok(v)
}

/// Générations du système de cette machine.
pub fn list() -> Result<Vec<Generation>> {
    list_in(Path::new(PROFILES_DIR), Path::new(BOOTED_SYSTEM))
}

/// Numéros des générations à supprimer selon `policy` (triés). Jamais la génération active ni
/// celle du démarrage. `Keep(n)` garde les `n` plus récentes en plus de celles-ci ;
/// `OlderThan(d)` retient celles dont la date précède `now - d` jours.
pub fn deletable(gens: &[Generation], policy: CleanPolicy, now: i64) -> Vec<u32> {
    let mut candidates: Vec<&Generation> =
        gens.iter().filter(|g| !g.current && !g.booted).collect();
    candidates.sort_by_key(|g| std::cmp::Reverse(g.number));
    let mut out: Vec<u32> = match policy {
        CleanPolicy::Keep(n) => candidates
            .iter()
            .skip(n as usize)
            .map(|g| g.number)
            .collect(),
        CleanPolicy::OlderThan(days) => {
            let limit = now.saturating_sub(i64::from(days) * 86_400);
            candidates
                .iter()
                .filter(|g| g.date < limit)
                .map(|g| g.number)
                .collect()
        }
    };
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn generation(number: u32, date: i64, current: bool, booted: bool) -> Generation {
        Generation {
            number,
            path: PathBuf::from(format!("/nix/store/{number}")),
            date,
            nixos_version: None,
            kernel_version: None,
            current,
            booted,
        }
    }

    #[test]
    fn link_numbers() {
        assert_eq!(link_number("system-12-link"), Some(12));
        assert_eq!(link_number("system-link"), None);
        assert_eq!(link_number("system-1a-link"), None);
        assert_eq!(link_number("user-1-link"), None);
        assert_eq!(link_number("system"), None);
    }

    #[test]
    fn keep_protects_current_and_booted() {
        // 1..=6 ; 6 active, 2 démarrée.
        let gens: Vec<Generation> = (1..=6).map(|n| generation(n, 0, n == 6, n == 2)).collect();
        assert_eq!(deletable(&gens, CleanPolicy::Keep(1), 0), vec![1, 3, 4]);
        assert_eq!(deletable(&gens, CleanPolicy::Keep(2), 0), vec![1, 3]);
        assert_eq!(
            deletable(&gens, CleanPolicy::Keep(100), 0),
            Vec::<u32>::new()
        );
        // La génération active n'est jamais retenue, même si elle est la plus ancienne.
        let gens = vec![
            generation(1, 0, true, false),
            generation(2, 0, false, false),
            generation(3, 0, false, false),
        ];
        assert_eq!(deletable(&gens, CleanPolicy::Keep(1), 0), vec![2]);
    }

    #[test]
    fn older_than_uses_date_and_protects() {
        let day = 86_400;
        let now = 100 * day;
        let gens = vec![
            generation(1, now - 40 * day, false, true),
            generation(2, now - 35 * day, false, false),
            generation(3, now - 31 * day, true, false),
            generation(4, now - 10 * day, false, false),
        ];
        assert_eq!(deletable(&gens, CleanPolicy::OlderThan(30), now), vec![2]);
        assert_eq!(deletable(&gens, CleanPolicy::OlderThan(5), now), vec![2, 4]);
        assert!(deletable(&gens, CleanPolicy::OlderThan(3650), now).is_empty());
    }

    #[test]
    fn lists_fake_profile_dir() {
        let d = tempfile::tempdir().unwrap();
        let store = d.path().join("store");
        let profiles = d.path().join("profiles");
        fs::create_dir_all(&profiles).unwrap();
        for n in 1..=3 {
            let sys = store.join(format!("hash{n}-nixos-system"));
            fs::create_dir_all(&sys).unwrap();
            fs::write(sys.join("nixos-version"), format!("25.11.{n}\n")).unwrap();
            symlink(&sys, link_path(&profiles, n)).unwrap();
        }
        // Noyau : par kernel-modules pour 1, par la cible de `kernel` pour 2.
        let s1 = store.join("hash1-nixos-system");
        fs::create_dir_all(s1.join("kernel-modules/lib/modules/6.1.2")).unwrap();
        let k = store.join("abcd-linux-6.18.68");
        fs::create_dir_all(&k).unwrap();
        symlink(k.join("bzImage"), store.join("hash2-nixos-system/kernel")).unwrap();
        symlink("system-3-link", profiles.join("system")).unwrap();
        // Bruit ignoré.
        fs::write(profiles.join("system-9-link"), "pas un lien").unwrap();
        symlink(&s1, profiles.join("autre-1-link")).unwrap();
        let booted = d.path().join("booted");
        symlink(store.join("hash2-nixos-system"), &booted).unwrap();

        let gens = list_in(&profiles, &booted).unwrap();
        assert_eq!(
            gens.iter().map(|g| g.number).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert_eq!(gens[0].kernel_version.as_deref(), Some("6.1.2"));
        assert_eq!(gens[1].kernel_version.as_deref(), Some("6.18.68"));
        assert_eq!(gens[2].kernel_version, None);
        assert_eq!(gens[0].nixos_version.as_deref(), Some("25.11.1"));
        assert!(gens[2].current && !gens[0].current);
        assert!(gens[1].booted && !gens[2].booted);
        assert_eq!(current_number(&profiles), Some(3));
        assert!(gens[0].date > 0);
        assert_eq!(deletable(&gens, CleanPolicy::Keep(1), 0), Vec::<u32>::new());
        assert!(list_in(&d.path().join("absent"), &booted).is_err());
    }
}
