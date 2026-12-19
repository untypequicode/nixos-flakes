//! Mise à niveau automatique : mise à jour en utilisateur, puis application par l'assistant
//! privilégié (qui revient lui-même à la génération précédente si l'activation échoue). En mode
//! `boot`, la génération est seulement installée pour le prochain démarrage.

use crate::error::{Error, Result};
use crate::helper::{self, Done, HelperEvent, Mode, Verb};
use crate::nix::{self, Privilege, UpdateReport};
use std::path::Path;

/// Issue d'une mise à niveau automatique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeOutcome {
    AlreadyUpToDate,
    Applied(UpdateReport),
    RolledBack {
        report: UpdateReport,
        reason: String,
    },
}

/// Complète le résumé d'une mise à niveau réussie : en mode `boot`, rien n'est activé avant le
/// prochain redémarrage.
pub fn applied_summary(mode: Mode, body: &str) -> String {
    match mode {
        Mode::Boot => format!("{body} (sera appliquée au prochain redémarrage)"),
        _ => body.to_string(),
    }
}

/// Opérations nécessaires, abstraites pour pouvoir les tester.
pub(crate) trait Backend {
    fn update(
        &mut self,
        repo: &Path,
        inputs: &[String],
        out: &mut dyn FnMut(&str),
    ) -> Result<UpdateReport>;
    /// Mode d'application (`switch` ou `boot`).
    fn mode(&self) -> Mode;
    /// `apply <mode>` par l'assistant privilégié.
    fn apply(
        &mut self,
        out: &mut dyn FnMut(&str),
        observe: &mut dyn FnMut(HelperEvent<'_>),
    ) -> Result<Done>;
}

struct Real(Privilege, Mode);

impl Backend for Real {
    fn mode(&self) -> Mode {
        self.1
    }
    fn update(
        &mut self,
        repo: &Path,
        inputs: &[String],
        out: &mut dyn FnMut(&str),
    ) -> Result<UpdateReport> {
        // Le verrou du dépôt est déjà tenu par `upgrade_inputs`.
        nix::update_inputs_unlocked(repo, inputs, out)
    }
    fn apply(
        &mut self,
        out: &mut dyn FnMut(&str),
        observe: &mut dyn FnMut(HelperEvent<'_>),
    ) -> Result<Done> {
        helper::run_observed(&Verb::Apply(self.1), self.0, None, out, observe)
    }
}

/// Met à jour `repo` (le dépôt système que l'assistant applique) et, si des inputs ont changé,
/// demande à l'assistant privilégié `apply <mode>`. En cas d'échec (y compris un retour arrière
/// effectué par l'assistant), le `flake.lock` d'origine est restauré.
pub fn upgrade(
    repo: &Path,
    privilege: Privilege,
    mode: Mode,
    out: &mut dyn FnMut(&str),
) -> Result<UpgradeOutcome> {
    upgrade_inputs(repo, &[], privilege, mode, out)
}

/// Comme [`upgrade`], en transmettant les événements bruts de l'assistant à `observe`
/// (progression de la construction).
pub fn upgrade_observed(
    repo: &Path,
    privilege: Privilege,
    mode: Mode,
    out: &mut dyn FnMut(&str),
    observe: &mut dyn FnMut(HelperEvent<'_>),
) -> Result<UpgradeOutcome> {
    let _lock = crate::repo_lock::acquire(repo)?;
    upgrade_with(&mut Real(privilege, mode), repo, &[], out, observe)
}

/// Comme `upgrade`, limité aux inputs `inputs` (vide = tous). En cas d'échec
/// de l'application, le `flake.lock` d'origine est restauré en entier.
pub fn upgrade_inputs(
    repo: &Path,
    inputs: &[String],
    privilege: Privilege,
    mode: Mode,
    out: &mut dyn FnMut(&str),
) -> Result<UpgradeOutcome> {
    // Verrou pris une seule fois pour toute la séquence ; `Real` appelle les
    // variantes sans verrou de `nix` (sinon auto-blocage).
    let _lock = crate::repo_lock::acquire(repo)?;
    upgrade_with(&mut Real(privilege, mode), repo, inputs, out, &mut |_| {})
}

fn restore_lock(path: &Path, backup: &Option<Vec<u8>>) -> Result<()> {
    match backup {
        Some(bytes) => crate::fsutil::write_atomic(path, bytes, None),
        None => match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::io(path, e)),
            _ => Ok(()),
        },
    }
}

pub(crate) fn upgrade_with(
    backend: &mut dyn Backend,
    repo: &Path,
    inputs: &[String],
    out: &mut dyn FnMut(&str),
    observe: &mut dyn FnMut(HelperEvent<'_>),
) -> Result<UpgradeOutcome> {
    let lock_path = repo.join("flake.lock");
    let backup = match std::fs::read(&lock_path) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(Error::io(&lock_path, e)),
    };
    let restore = |out: &mut dyn FnMut(&str)| -> Option<String> {
        match restore_lock(&lock_path, &backup) {
            Ok(()) => {
                out("flake.lock d'origine restauré.");
                None
            }
            Err(e) => Some(format!("Restauration de flake.lock impossible : {e}")),
        }
    };

    out("Mise à jour des verrous…");
    let report = match backend.update(repo, inputs, out) {
        Ok(r) => r,
        Err(e) => {
            return Err(match restore_lock(&lock_path, &backup) {
                Ok(()) => e,
                Err(re) => Error::RestoreFailed {
                    original: e.to_string(),
                    restore: re.to_string(),
                },
            });
        }
    };
    if report.changes.is_empty() {
        out("Tout est à jour.");
        return Ok(UpgradeOutcome::AlreadyUpToDate);
    }

    out(match backend.mode() {
        Mode::Boot => "Installation de la configuration pour le prochain démarrage…",
        _ => "Application de la configuration…",
    });
    let failure = match backend.apply(out, observe) {
        Ok(Done::Ok) => return Ok(UpgradeOutcome::Applied(report)),
        Ok(Done::RolledBack(reason)) => {
            out(&format!("Échec de l'application : {reason}"));
            let mut reason = reason;
            if let Some(e) = restore(out) {
                reason.push_str(&format!("\n{e}"));
            }
            return Ok(UpgradeOutcome::RolledBack { report, reason });
        }
        Ok(Done::Failed(reason)) => Error::Helper(format!("application échouée : {reason}")),
        Ok(Done::Cancelled) => Error::Helper("application annulée".into()),
        Err(e) => e,
    };
    // Rien n'a été activé (construction échouée, annulée ou autorisation refusée).
    out(&format!("Échec de l'application : {failure}"));
    Err(match restore(out) {
        None => failure,
        Some(re) => Error::RestoreFailed {
            original: failure.to_string(),
            restore: re,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lock::InputChange;
    use std::fs;

    struct Fake {
        new_lock: &'static str,
        changes: usize,
        update_ok: bool,
        apply: Option<Result<Done>>,
        mode: Mode,
        calls: Vec<&'static str>,
    }

    fn fake(changes: usize, apply: Result<Done>) -> Fake {
        Fake {
            new_lock: "NOUVEAU",
            changes,
            update_ok: true,
            mode: Mode::Switch,
            apply: Some(apply),
            calls: vec![],
        }
    }

    fn cmd_err() -> Error {
        Error::Command {
            program: "nix".into(),
            status: "code 1".into(),
            tail: "réseau cassé".into(),
        }
    }

    impl Backend for Fake {
        fn mode(&self) -> Mode {
            self.mode
        }
        fn update(
            &mut self,
            repo: &Path,
            _: &[String],
            _: &mut dyn FnMut(&str),
        ) -> Result<UpdateReport> {
            self.calls.push("update");
            fs::write(repo.join("flake.lock"), self.new_lock).unwrap();
            if !self.update_ok {
                return Err(cmd_err());
            }
            Ok(UpdateReport {
                repo: repo.to_path_buf(),
                changes: (0..self.changes)
                    .map(|i| InputChange {
                        name: format!("i{i}"),
                        old_rev: None,
                        new_rev: None,
                        old_date: None,
                        new_date: None,
                    })
                    .collect(),
            })
        }
        fn apply(
            &mut self,
            _: &mut dyn FnMut(&str),
            _: &mut dyn FnMut(HelperEvent<'_>),
        ) -> Result<Done> {
            self.calls.push("apply");
            self.apply.take().unwrap()
        }
    }

    fn repo_with_lock(content: &str) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("flake.lock"), content).unwrap();
        d
    }

    fn lock(d: &tempfile::TempDir) -> String {
        fs::read_to_string(d.path().join("flake.lock")).unwrap()
    }

    #[test]
    fn up_to_date_does_not_apply() {
        let d = repo_with_lock("ORIGINE");
        let mut f = fake(0, Ok(Done::Ok));
        let r = upgrade_with(&mut f, d.path(), &[], &mut |_| {}, &mut |_| {}).unwrap();
        assert_eq!(r, UpgradeOutcome::AlreadyUpToDate);
        assert_eq!(f.calls, ["update"]);
    }

    #[test]
    fn success_keeps_new_lock() {
        let d = repo_with_lock("ORIGINE");
        let mut f = fake(2, Ok(Done::Ok));
        let r = upgrade_with(&mut f, d.path(), &[], &mut |_| {}, &mut |_| {}).unwrap();
        assert!(matches!(r, UpgradeOutcome::Applied(ref rep) if rep.changes.len() == 2));
        assert_eq!(f.calls, ["update", "apply"]);
        assert_eq!(lock(&d), "NOUVEAU");
    }

    #[test]
    fn boot_mode_announces_next_restart_and_restores_lock_on_failure() {
        let d = repo_with_lock("ORIGINE");
        let mut f = fake(1, Ok(Done::Ok));
        f.mode = Mode::Boot;
        let mut lines = Vec::new();
        let r = upgrade_with(
            &mut f,
            d.path(),
            &[],
            &mut |l| lines.push(l.to_string()),
            &mut |_| {},
        )
        .unwrap();
        assert!(matches!(r, UpgradeOutcome::Applied(_)));
        assert!(lines.iter().any(|l| l.contains("prochain démarrage")));
        assert_eq!(lock(&d), "NOUVEAU");
        assert_eq!(
            applied_summary(Mode::Boot, "a, b"),
            "a, b (sera appliquée au prochain redémarrage)"
        );
        assert_eq!(applied_summary(Mode::Switch, "a, b"), "a, b");

        // Échec : le verrou d'origine est restauré, sans autre action.
        let d = repo_with_lock("ORIGINE");
        let mut f = fake(1, Ok(Done::RolledBack("bootloader".into())));
        f.mode = Mode::Boot;
        let r = upgrade_with(&mut f, d.path(), &[], &mut |_| {}, &mut |_| {}).unwrap();
        assert!(matches!(r, UpgradeOutcome::RolledBack { .. }));
        assert_eq!(f.calls, ["update", "apply"]);
        assert_eq!(lock(&d), "ORIGINE");
    }

    #[test]
    fn helper_rollback_restores_lock() {
        let d = repo_with_lock("ORIGINE");
        let mut f = fake(1, Ok(Done::RolledBack("activation échouée".into())));
        let mut lines = Vec::new();
        let r = upgrade_with(
            &mut f,
            d.path(),
            &[],
            &mut |l| lines.push(l.to_string()),
            &mut |_| {},
        )
        .unwrap();
        match r {
            UpgradeOutcome::RolledBack { report, reason } => {
                assert_eq!(report.changes.len(), 1);
                assert!(reason.contains("activation échouée"));
            }
            o => panic!("inattendu : {o:?}"),
        }
        assert_eq!(f.calls, ["update", "apply"]);
        assert_eq!(lock(&d), "ORIGINE");
        assert!(lines.iter().any(|l| l.contains("restauré")));
    }

    #[test]
    fn helper_failure_cancel_or_error_restore_lock_and_error() {
        for apply in [
            Ok(Done::Failed("nix build (code 1)".into())),
            Ok(Done::Cancelled),
            Err(Error::Helper("autorisation refusée".into())),
        ] {
            let d = repo_with_lock("ORIGINE");
            let mut f = fake(1, apply);
            assert!(matches!(
                upgrade_with(&mut f, d.path(), &[], &mut |_| {}, &mut |_| {}),
                Err(Error::Helper(_))
            ));
            assert_eq!(lock(&d), "ORIGINE");
        }
    }

    #[test]
    fn missing_lock_is_removed_on_failure() {
        let d = tempfile::tempdir().unwrap();
        let mut f = fake(1, Ok(Done::RolledBack("x".into())));
        upgrade_with(&mut f, d.path(), &[], &mut |_| {}, &mut |_| {}).unwrap();
        assert!(!d.path().join("flake.lock").exists());
    }

    #[test]
    fn update_failure_restores_lock_and_errors() {
        let d = repo_with_lock("ORIGINE");
        let mut f = fake(1, Ok(Done::Ok));
        f.update_ok = false;
        assert!(upgrade_with(&mut f, d.path(), &[], &mut |_| {}, &mut |_| {}).is_err());
        assert_eq!(f.calls, ["update"]);
        assert_eq!(lock(&d), "ORIGINE");
    }
}
