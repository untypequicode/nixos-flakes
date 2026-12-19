//! Actions de l'assistant : application, retour arrière, changement de génération, nettoyage.

use crate::run::{self, command, say, step, RunError};
use nixos_flakes_core::generations::{self, PROFILES_DIR};
use nixos_flakes_core::helper::{self, CleanPolicy, Done, Mode, Step, Target};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// Profil système.
const SYSTEM_PROFILE: &str = "/nix/var/nix/profiles/system";
/// Système actif (mise à jour des entrées de démarrage après nettoyage).
const CURRENT_SWITCH: &str = "/run/current-system/bin/switch-to-configuration";

pub struct Ctx {
    cancel: Arc<AtomicBool>,
    units: AtomicU32,
}

/// Erreur lisible d'une étape.
type StepResult<T> = Result<T, String>;

impl Ctx {
    pub fn new(cancel: Arc<AtomicBool>) -> Self {
        Ctx {
            cancel,
            units: AtomicU32::new(0),
        }
    }

    /// `apply <mode>` : construction, profil (switch/boot), activation ; si l'activation
    /// échoue après le changement de profil, retour à la génération précédente.
    pub fn apply(&self, mode: Mode) -> Done {
        let target = match helper::resolve_target(
            Path::new(helper::SYSTEM_CONFIG),
            Path::new(helper::LEGACY_REPO),
            Path::new(helper::HOSTNAME_FILE),
            true,
        ) {
            Ok(t) => t,
            Err(e) => return Done::Failed(e),
        };
        say(&format!(
            "Dépôt système : {} (configuration {})",
            target.repo.display(),
            target.attr
        ));
        let system = match self.build(&target) {
            Ok(p) => p,
            Err(d) => return d,
        };
        if mode == Mode::Test {
            step(Step::Activate);
            return match self.activate(&system, mode) {
                Ok(()) => Done::Ok,
                Err(e) => Done::Failed(e),
            };
        }
        let prev = generations::current_number(Path::new(PROFILES_DIR));
        step(Step::Profile);
        let sys = system.to_string_lossy();
        if let Err(e) = run::run_ok("nix-env", &["-p", SYSTEM_PROFILE, "--set", &sys]) {
            return Done::Failed(format!("mise à jour du profil impossible : {e}"));
        }
        step(Step::Activate);
        self.activate_or_revert(&system, mode, prev)
    }

    /// `rollback` : génération existante précédant l'active.
    pub fn rollback(&self) -> Done {
        let (gens, current) = match self.gens() {
            Ok(v) => v,
            Err(e) => return Done::Failed(e),
        };
        let Some(cur) = current else {
            return Done::Failed("génération active inconnue".into());
        };
        match previous_generation(&gens, cur) {
            Some(n) => self.switch_generation(n, Some(cur)),
            None => Done::Failed(format!("aucune génération antérieure à la {cur}")),
        }
    }

    /// `switch-to <n>` : la génération doit exister.
    pub fn switch_to(&self, n: u32) -> Done {
        let (gens, current) = match self.gens() {
            Ok(v) => v,
            Err(e) => return Done::Failed(e),
        };
        if !gens.contains(&n) {
            return Done::Failed(format!("la génération {n} n'existe pas"));
        }
        self.switch_generation(n, current)
    }

    /// `clean` : supprime les générations retenues par la politique, nettoie le store puis
    /// met à jour les entrées de démarrage.
    pub fn clean(&self, policy: CleanPolicy) -> Done {
        let gens = match generations::list() {
            Ok(g) => g,
            Err(e) => return Done::Failed(e.to_string()),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let del = generations::deletable(&gens, policy, now);
        if del.is_empty() {
            say("Aucune génération à supprimer.");
            return Done::Ok;
        }
        let nums: Vec<String> = del.iter().map(u32::to_string).collect();
        say(&format!("Générations supprimées : {}", nums.join(", ")));
        step(Step::Gc);
        let mut args = vec!["-p", SYSTEM_PROFILE, "--delete-generations"];
        args.extend(nums.iter().map(String::as_str));
        if let Err(e) = run::run_ok("nix-env", &args) {
            return Done::Failed(format!("suppression des générations impossible : {e}"));
        }
        if let Err(e) = run::run_ok("nix-store", &["--gc"]) {
            return Done::Failed(format!("nettoyage du store impossible : {e}"));
        }
        step(Step::Bootloader);
        if let Err(e) = run::run_ok(CURRENT_SWITCH, &["boot"]) {
            return Done::Failed(format!(
                "mise à jour des entrées de démarrage impossible : {e}"
            ));
        }
        Done::Ok
    }

    fn gens(&self) -> StepResult<(Vec<u32>, Option<u32>)> {
        let gens = generations::list().map_err(|e| e.to_string())?;
        let current = gens.iter().find(|g| g.current).map(|g| g.number);
        Ok((gens.iter().map(|g| g.number).collect(), current))
    }

    /// Construction (annulable) ; renvoie le chemin du système construit.
    fn build(&self, target: &Target) -> Result<PathBuf, Done> {
        step(Step::Build);
        // Une demande d'annulation antérieure à la construction est ignorée.
        self.cancel.store(false, Ordering::Release);
        let installable = target.installable();
        let mut cmd = command(
            "nix",
            &[
                "--extra-experimental-features",
                "nix-command flakes",
                "build",
                "--no-link",
                "--print-out-paths",
                "--log-format",
                "internal-json",
                "-v",
                &installable,
            ],
        );
        cmd.envs(git_safe_env(&target.repo, repo_owner(&target.repo)));
        match run::run(cmd, true, Some(&self.cancel)) {
            Err(RunError::Cancelled) => Err(Done::Cancelled),
            Err(RunError::Spawn(e)) => Err(Done::Failed(e)),
            Ok((s, _)) if !s.success() => Err(Done::Failed(format!(
                "échec de la construction (nix build, {s})"
            ))),
            Ok((_, lines)) => {
                let p = out_path(&lines).map_err(Done::Failed)?;
                if !p.join("bin/switch-to-configuration").is_file() {
                    return Err(Done::Failed(format!(
                        "{} n'est pas un système NixOS (bin/switch-to-configuration absent)",
                        p.display()
                    )));
                }
                say(&format!("Construit : {}", p.display()));
                Ok(p)
            }
        }
    }

    /// Change la génération du profil puis l'active (`switch`), avec retour à `prev` si besoin.
    fn switch_generation(&self, n: u32, prev: Option<u32>) -> Done {
        step(Step::Profile);
        let ns = n.to_string();
        if let Err(e) = run::run_ok(
            "nix-env",
            &["-p", SYSTEM_PROFILE, "--switch-generation", &ns],
        ) {
            return Done::Failed(format!("changement de génération impossible : {e}"));
        }
        let path = match generation_path(n) {
            Ok(p) => p,
            Err(e) => return Done::Failed(e),
        };
        step(Step::Activate);
        self.activate_or_revert(&path, Mode::Switch, prev.filter(|&p| p != n))
    }

    /// Active `system` ; en cas d'échec, remet le profil sur `prev` et le réactive.
    fn activate_or_revert(&self, system: &Path, mode: Mode, prev: Option<u32>) -> Done {
        let err = match self.activate(system, mode) {
            Ok(()) => return Done::Ok,
            Err(e) => e,
        };
        let Some(prev) = prev else {
            return Done::Failed(format!("{err} ; aucune génération précédente connue"));
        };
        say(&format!("{err} : retour à la génération {prev}."));
        step(Step::Rollback);
        let ps = prev.to_string();
        let revert = run::run_ok(
            "nix-env",
            &["-p", SYSTEM_PROFILE, "--switch-generation", &ps],
        )
        .and_then(|()| generation_path(prev))
        .and_then(|p| self.activate(&p, mode));
        match revert {
            Ok(()) => Done::RolledBack(format!("{err} ; génération {prev} réactivée")),
            Err(e) => Done::Failed(format!(
                "{err} ; retour à la génération {prev} impossible : {e}"
            )),
        }
    }

    /// `switch-to-configuration <mode>` dans une unité transitoire (`systemd-run`) : elle
    /// survit à la fin de la session et à celle de l'assistant. Son journal est ensuite relu.
    fn activate(&self, system: &Path, mode: Mode) -> StepResult<()> {
        let unit = format!(
            "nixos-flakes-switch-{}-{}",
            std::process::id(),
            self.units.fetch_add(1, Ordering::Relaxed)
        );
        let since = format!(
            "@{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs())
        );
        let stc = system.join("bin/switch-to-configuration");
        let stc = stc.to_string_lossy();
        let unit_arg = format!("--unit={unit}");
        let desc = format!(
            "--description=nixos-flakes : activation ({})",
            mode.as_str()
        );
        let res = run::run(
            command(
                "systemd-run",
                &[
                    &unit_arg,
                    &desc,
                    "--collect",
                    "--wait",
                    "--quiet",
                    "--no-ask-password",
                    "--service-type=exec",
                    "--property=SyslogIdentifier=nixos-flakes-switch",
                    "--",
                    &stc,
                    mode.as_str(),
                ],
            ),
            false,
            None,
        );
        // Journal de l'activation (sa sortie ne nous parvient pas directement).
        let _ = run::run(
            command(
                "journalctl",
                &[
                    "--no-pager",
                    "--quiet",
                    "--output=cat",
                    "--unit",
                    &unit,
                    "--since",
                    &since,
                ],
            ),
            false,
            None,
        );
        match res {
            Ok((s, _)) if s.success() => Ok(()),
            Ok((s, _)) => Err(format!("échec de l'activation ({}, {s})", mode.as_str())),
            Err(RunError::Spawn(e)) => Err(e),
            Err(RunError::Cancelled) => Err("activation interrompue".into()),
        }
    }
}

/// Plus grande génération existante strictement inférieure à `current`.
pub fn previous_generation(gens: &[u32], current: u32) -> Option<u32> {
    gens.iter().copied().filter(|&n| n < current).max()
}

/// Système (chemin du store) de la génération `n`.
fn generation_path(n: u32) -> StepResult<PathBuf> {
    let link = generations::link_path(Path::new(PROFILES_DIR), n);
    link.canonicalize()
        .map_err(|e| format!("génération {n} introuvable : {e}"))
}

/// Chemin de sortie de `nix build --print-out-paths` : une seule ligne, un élément direct de
/// `/nix/store`, sans caractère suspect.
pub fn out_path(lines: &[String]) -> StepResult<PathBuf> {
    let non_empty: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    let [line] = non_empty.as_slice() else {
        return Err(format!(
            "sortie inattendue de nix build ({} ligne(s))",
            non_empty.len()
        ));
    };
    let p = Path::new(line);
    let name = line.strip_prefix("/nix/store/").unwrap_or_default();
    let ok = p.parent() == Some(Path::new("/nix/store"))
        && name.len() > 33
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'));
    if ok {
        Ok(p.to_path_buf())
    } else {
        Err(format!(
            "chemin de sortie refusé : « {} »",
            helper::sanitize_line(line)
        ))
    }
}

fn repo_owner(repo: &Path) -> u32 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(repo).map_or(0, |m| m.uid())
}

/// `safe.directory` (chemins exacts) pour un dépôt qui n'appartient pas à root : le dépôt et
/// la racine de son arbre git s'il est dans un sous-dossier.
pub fn git_safe_env(repo: &Path, owner: u32) -> Vec<(String, String)> {
    if owner == 0 {
        return Vec::new();
    }
    let mut dirs = vec![repo.to_path_buf()];
    if let Some(root) = repo.ancestors().find(|a| a.join(".git").exists()) {
        if root != repo {
            dirs.push(root.to_path_buf());
        }
    }
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), dirs.len().to_string())];
    for (i, d) in dirs.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{i}"), "safe.directory".into()));
        env.push((
            format!("GIT_CONFIG_VALUE_{i}"),
            d.to_string_lossy().into_owned(),
        ));
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn out_path_validation() {
        let good = "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-nixos-system-machine-25.11";
        assert_eq!(out_path(&s(&[good, ""])).unwrap(), PathBuf::from(good));
        for bad in [
            &[][..],
            &[good, good],
            &["/tmp/x"],
            &["/nix/store/court"],
            &["/nix/store/0123456789abcdfghijklmnpqrsvwxyz-a/b"],
            &["/nix/store/0123456789abcdfghijklmnpqrsvwxyz-a b"],
            &["/nix/store/../etc/0123456789abcdfghijklmnpqrsvwxyz"],
        ] {
            assert!(out_path(&s(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn previous_generation_skips_missing() {
        assert_eq!(previous_generation(&[1, 4, 7, 9], 9), Some(7));
        assert_eq!(previous_generation(&[1, 4, 7, 9], 7), Some(4));
        assert_eq!(previous_generation(&[3], 3), None);
        // L'active n'est pas forcément la plus récente.
        assert_eq!(previous_generation(&[1, 2, 3], 2), Some(1));
    }

    #[test]
    fn safe_directory_only_for_foreign_owner() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".git")).unwrap();
        let sub = d.path().join("nixos");
        std::fs::create_dir_all(&sub).unwrap();
        assert!(git_safe_env(&sub, 0).is_empty());
        let env = git_safe_env(&sub, 1000);
        assert!(env.contains(&("GIT_CONFIG_COUNT".into(), "2".into())));
        assert!(env.contains(&("GIT_CONFIG_KEY_0".into(), "safe.directory".into())));
        assert!(env.contains(&("GIT_CONFIG_VALUE_0".into(), sub.display().to_string())));
        assert!(env.contains(&("GIT_CONFIG_VALUE_1".into(), d.path().display().to_string())));
        assert!(env.iter().all(|(_, v)| v != "*"));
    }
}
