//! Exécutant réel des jobs : appelle la bibliothèque (synchrone) et traduit les issues.

use super::app::{App, CheckResult};
use super::jobs::{Effect, JobIo, Outcome, RunCtx, Runner};
use crate::report::ChangeJson;
use nixos_flakes_core::config::{Config, Role};
use nixos_flakes_core::daemon::{now_unix, UpgradeOutcomeKind, UpgradeRecord};
use nixos_flakes_core::generations;
use nixos_flakes_core::git;
use nixos_flakes_core::helper::{self, Done, HelperEvent, Verb};
use nixos_flakes_core::jobs::{Finish, JobSpec};
use nixos_flakes_core::nix::{self, Privilege};
use nixos_flakes_core::nixlog::BuildProgress;
use nixos_flakes_core::upgrade::{self, UpgradeOutcome};
use nixos_flakes_core::{repo_lock, Error};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Exécutant des jobs du démon.
pub struct RealRunner;

fn failed(error: impl Into<String>, piste: Option<&str>) -> Outcome {
    Outcome::new(Finish::Failed {
        error: error.into(),
        piste: piste.map(str::to_string),
    })
}

fn from_error(e: &Error) -> Outcome {
    Outcome::new(Finish::from_error(e))
}

fn ok(summary: impl Into<String>, data: serde_json::Value) -> Outcome {
    Outcome::new(Finish::Succeeded {
        summary: summary.into(),
        data,
    })
}

fn changes_json(changes: &[nixos_flakes_core::lock::InputChange]) -> Vec<ChangeJson> {
    changes.iter().map(ChangeJson::from).collect()
}

/// Vérifie les dépôts surveillés (dépôt système et suivis) ; bloquant.
pub fn check_all(config: &Result<Config, String>) -> (Vec<CheckResult>, Option<String>) {
    match config {
        Ok(c) => (
            App::monitored(c)
                .into_iter()
                .map(|repo| {
                    let r = nix::check(&repo)
                        .map(|r| r.changes)
                        .map_err(|e| e.to_string());
                    (repo, r)
                })
                .collect(),
            None,
        ),
        Err(e) => (Vec::new(), Some(e.clone())),
    }
}

/// Suit la progression de l'assistant privilégié.
struct Observer<'a> {
    io: &'a JobIo,
    build: BuildProgress,
}

impl Observer<'_> {
    fn event(&mut self, e: HelperEvent<'_>) {
        match e {
            HelperEvent::Step(s) => self.io.progress(|p| {
                p.phase = Some(s.label().to_string());
                if s != helper::Step::Build {
                    p.current = None;
                }
            }),
            HelperEvent::Nix(line) => {
                if self.build.feed(line) {
                    let b = &self.build;
                    let (percent, detail, current) = (b.percent(), b.summary(), b.current.clone());
                    self.io.progress(|p| {
                        p.percent = percent;
                        p.detail = (!detail.is_empty()).then_some(detail);
                        p.current = current;
                    });
                }
            }
        }
    }
}

/// Lance l'assistant et traduit son issue.
fn run_helper(verb: Verb, io: &JobIo, success: &str) -> Outcome {
    let mut obs = Observer {
        io,
        build: BuildProgress::default(),
    };
    let res = helper::run_observed(
        &verb,
        Privilege::Pkexec,
        None,
        &mut |l| io.line(l),
        &mut |e| obs.event(e),
    );
    let out = match res {
        Ok(Done::Ok) => ok(success, serde_json::Value::Null),
        Ok(Done::RolledBack(reason)) => Outcome::new(Finish::RolledBack {
            error: format!(
                "échec de l'activation ; la génération précédente a été réactivée.\n{reason}"
            ),
            data: serde_json::Value::Null,
        }),
        Ok(Done::Cancelled) => Outcome::new(Finish::Cancelled),
        Ok(Done::Failed(reason)) => failed(format!("échec : {reason}"), None),
        Err(e) => from_error(&e),
    };
    out.with(Effect::SystemChanged)
}

fn pkg_plan(spec: &JobSpec, repo: &Path) -> Result<Vec<crate::pkg::Change>, String> {
    match spec {
        JobSpec::PkgAdd {
            name,
            file,
            location,
            ..
        } => crate::pkg::plan_add(repo, file, location, name),
        JobSpec::PkgRemove {
            name,
            file,
            location,
            ..
        } => crate::pkg::plan_remove(repo, file, location, name),
        JobSpec::PkgMove {
            name,
            from_file,
            from_location,
            to_file,
            to_location,
            ..
        } => {
            crate::pkg::plan_move_parts(repo, from_file, from_location, to_file, to_location, name)
        }
        _ => Err("pas une opération sur les paquets".into()),
    }
}

/// Aperçu (diffs) d'une opération sur les paquets, sans rien écrire.
pub fn pkg_preview(spec: &JobSpec, repo: &Path) -> Result<serde_json::Value, String> {
    let changes = pkg_plan(spec, repo)?;
    let (diffs, nix_checked) = crate::pkg::preview(&changes)?;
    Ok(json!({ "changes": diffs, "nix_checked": nix_checked }))
}

fn upgrade_body(changes: &[nixos_flakes_core::lock::InputChange]) -> String {
    crate::commands::upgrade_body(changes)
}

impl Runner for RealRunner {
    fn run(&self, ctx: &RunCtx, io: &JobIo) -> Outcome {
        let repo = || -> Result<PathBuf, Outcome> {
            ctx.repo.clone().ok_or_else(|| failed("aucun dépôt", None))
        };
        match &ctx.spec {
            JobSpec::Check { repo: None } => {
                io.line("Vérification du dépôt système et des dépôts suivis…");
                let (results, config_error) = check_all(&ctx.config);
                if nixos_flakes_core::cancel::requested() {
                    return Outcome::new(Finish::Cancelled);
                }
                let mut total = 0;
                let mut repos = Vec::new();
                for (path, r) in &results {
                    match r {
                        Ok(c) => {
                            total += c.len();
                            io.line(&format!("{} : {} mise(s) à jour", path.display(), c.len()));
                        }
                        Err(e) => io.line(&format!("{} : erreur : {e}", path.display())),
                    }
                    repos.push(check_json(path, r));
                }
                let effect = Effect::Checked {
                    results,
                    full: true,
                    config_error: config_error.clone(),
                };
                match config_error {
                    Some(e) => failed(e, None).with(effect),
                    None => ok(
                        format!("{total} mise(s) à jour disponible(s)"),
                        json!({ "repos": repos }),
                    )
                    .with(effect),
                }
            }
            JobSpec::Check { repo: Some(_) } => {
                let path = match repo() {
                    Ok(p) => p,
                    Err(o) => return o,
                };
                io.line(&format!("Vérification de {}…", path.display()));
                let r = nix::check(&path)
                    .map(|r| r.changes)
                    .map_err(|e| e.to_string());
                if nixos_flakes_core::cancel::requested() {
                    return Outcome::new(Finish::Cancelled);
                }
                let data = json!({ "repos": [check_json(&path, &r)] });
                let effect = Effect::Checked {
                    results: vec![(path, r.clone())],
                    full: false,
                    config_error: None,
                };
                match r {
                    Ok(c) => {
                        for ch in &c {
                            io.line(&format!("  {}", crate::commands::change_line(ch)));
                        }
                        ok(format!("{} mise(s) à jour disponible(s)", c.len()), data).with(effect)
                    }
                    Err(e) => failed(e, None).with(effect),
                }
            }
            JobSpec::Update { inputs, commit, .. } => {
                let path = match repo() {
                    Ok(p) => p,
                    Err(o) => return o,
                };
                let report = match nix::update_inputs(&path, inputs, &mut |l| io.line(l)) {
                    Ok(r) => r,
                    Err(e) => return from_error(&e),
                };
                let names: Vec<String> = report.changes.iter().map(|c| c.name.clone()).collect();
                for c in &report.changes {
                    io.line(&format!("  {}", crate::commands::change_line(c)));
                }
                let mut committed = false;
                if *commit && !report.changes.is_empty() {
                    match git::state(&path) {
                        Ok(s) if s.is_repo => {
                            let msg = git::lock_commit_message(&report.changes);
                            if let Err(e) = git::commit_lock(&path, &msg, &mut |l| io.line(l)) {
                                return from_error(&e).with(Effect::Updated {
                                    repo: path.clone(),
                                    names,
                                });
                            }
                            committed = true;
                        }
                        _ => io.line("Ce dépôt n'est pas un dépôt git : aucun commit."),
                    }
                }
                let summary = if report.changes.is_empty() {
                    "aucun input n'a changé".to_string()
                } else {
                    format!("{} input(s) mis à jour", report.changes.len())
                };
                let all = if inputs.is_empty() { Vec::new() } else { names };
                ok(
                    summary,
                    json!({ "changes": changes_json(&report.changes), "committed": committed }),
                )
                .with(Effect::Updated {
                    repo: path.clone(),
                    names: all,
                })
                .with(Effect::ReposChanged(vec![path]))
            }
            JobSpec::Commit { message, all, .. } => {
                let path = match repo() {
                    Ok(p) => p,
                    Err(o) => return o,
                };
                let res = if *all {
                    git::commit_all(&path, message.as_deref().unwrap_or_default(), &mut |l| {
                        io.line(l)
                    })
                } else {
                    let msg = message
                        .clone()
                        .filter(|m| !m.trim().is_empty())
                        .unwrap_or_else(|| "flake.lock : mise à jour des inputs".to_string());
                    git::commit_lock(&path, &msg, &mut |l| io.line(l))
                };
                match res {
                    Ok(()) => ok("commit créé", serde_json::Value::Null)
                        .with(Effect::ReposChanged(vec![path])),
                    Err(e) => from_error(&e),
                }
            }
            JobSpec::Push { .. } => {
                let path = match repo() {
                    Ok(p) => p,
                    Err(o) => return o,
                };
                match git::push(&path, &mut |l| io.line(l)) {
                    Ok(()) => ok("commits envoyés", serde_json::Value::Null)
                        .with(Effect::ReposChanged(vec![path])),
                    Err(e) => from_error(&e),
                }
            }
            JobSpec::Fetch { .. } | JobSpec::Sync { .. } => {
                let pull = matches!(ctx.spec, JobSpec::Sync { .. });
                let path = match repo() {
                    Ok(p) => p,
                    Err(o) => return o,
                };
                if let Err(e) = git::fetch(&path, &mut |l| io.line(l)) {
                    return from_error(&e);
                }
                let status = match git::sync_status(&path) {
                    Ok(s) => s,
                    Err(e) => return from_error(&e),
                };
                io.line(&status.summary());
                if pull {
                    if let Err(e) = git::pull_ff(&path, &mut |l| io.line(l)) {
                        return from_error(&e).with(Effect::ReposChanged(vec![path]));
                    }
                }
                let summary = if pull && status.behind > 0 {
                    format!("{} commit(s) récupéré(s)", status.behind)
                } else {
                    status.summary()
                };
                ok(summary, sync_json(&status)).with(Effect::ReposChanged(vec![path]))
            }
            JobSpec::Apply { .. } => {
                let target = match helper::system_target() {
                    Ok(t) => t,
                    Err(e) => {
                        return failed(
                            format!("dépôt système de la machine : {e}"),
                            Some("définissez `services.nixos-flakes.flakePath` dans la configuration NixOS puis reconstruisez."),
                        )
                    }
                };
                io.line(&format!(
                    "Configuration « {} » de {}",
                    target.attr,
                    target.repo.display()
                ));
                let _lock = match repo_lock::acquire(&target.repo) {
                    Ok(l) => l,
                    Err(e) => return from_error(&e),
                };
                let verb = ctx.spec.helper_verb().unwrap_or(Verb::Rollback);
                run_helper(verb, io, "configuration appliquée")
            }
            JobSpec::Rollback {} => {
                run_helper(Verb::Rollback, io, "génération précédente réactivée")
            }
            JobSpec::SwitchTo { generation } => {
                if let Ok(gens) = generations::list() {
                    if !gens.iter().any(|g| g.number == *generation) {
                        return failed(format!("la génération {generation} n'existe pas"), None);
                    }
                }
                run_helper(
                    Verb::SwitchTo(*generation),
                    io,
                    &format!("génération {generation} activée"),
                )
            }
            JobSpec::Clean { .. } => {
                let policy = match ctx.spec.clean_policy() {
                    Ok(p) => p,
                    Err(e) => return failed(e, None),
                };
                let gens = match generations::list() {
                    Ok(g) => g,
                    Err(e) => return from_error(&e),
                };
                let del = generations::deletable(&gens, policy, now_unix());
                if del.is_empty() {
                    return ok("aucune génération à supprimer", json!({ "deleted": [] }));
                }
                let list: Vec<String> = del.iter().map(u32::to_string).collect();
                io.line(&format!("Générations à supprimer : {}", list.join(", ")));
                let mut o = run_helper(Verb::Clean(policy), io, "nettoyage terminé");
                if let Finish::Succeeded { data, .. } = &mut o.finish {
                    *data = json!({ "deleted": del });
                }
                o
            }
            JobSpec::Upgrade {} => run_upgrade(io),
            JobSpec::PkgAdd { .. } | JobSpec::PkgRemove { .. } | JobSpec::PkgMove { .. } => {
                let path = match repo() {
                    Ok(p) => p,
                    Err(o) => return o,
                };
                let res = pkg_plan(&ctx.spec, &path)
                    .and_then(|ch| crate::pkg::apply_changes(ch, &mut |l| io.line(l)));
                match res {
                    Ok(files) if files.is_empty() => {
                        ok("aucun changement", json!({ "files": files }))
                    }
                    Ok(files) => {
                        io.line("Rien n'est appliqué : lancez une application pour activer.");
                        ok(
                            format!("{} fichier(s) écrit(s)", files.len()),
                            json!({ "files": files }),
                        )
                        .with(Effect::ReposChanged(vec![path]))
                    }
                    Err(e) => failed(e, None),
                }
            }
        }
    }
}

fn check_json(
    path: &Path,
    r: &Result<Vec<nixos_flakes_core::lock::InputChange>, String>,
) -> serde_json::Value {
    json!({
        "id": nixos_flakes_core::status::repo_id(path),
        "path": path.display().to_string(),
        "updates": r.as_ref().ok().map(|c| changes_json(c)),
        "error": r.as_ref().err(),
    })
}

/// JSON de l'état de synchronisation.
pub fn sync_json(s: &git::SyncStatus) -> serde_json::Value {
    json!({
        "branch": s.branch,
        "upstream": s.upstream,
        "ahead": s.ahead,
        "behind": s.behind,
        "dirty": s.dirty,
        "summary": s.summary(),
    })
}

fn run_upgrade(io: &JobIo) -> Outcome {
    let record = |outcome, message: String| UpgradeRecord {
        outcome,
        finished_at: now_unix(),
        message,
    };
    let target = match helper::system_target() {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("dépôt système de la machine : {e}");
            return failed(msg.clone(), Some("définissez `services.nixos-flakes.flakePath` dans la configuration NixOS puis reconstruisez."))
                .with(Effect::Upgrade(record(UpgradeOutcomeKind::Failed, msg)));
        }
    };
    let mode = match helper::system_apply_mode() {
        Ok(m) => m,
        Err(msg) => {
            return failed(msg.clone(), None)
                .with(Effect::Upgrade(record(UpgradeOutcomeKind::Failed, msg)));
        }
    };
    io.line(&format!(
        "Mise à niveau de {} (configuration « {} »)",
        target.repo.display(),
        target.attr
    ));
    let mut obs = Observer {
        io,
        build: BuildProgress::default(),
    };
    io.progress(|p| p.phase = Some("Mise à jour des verrous…".into()));
    let res = upgrade::upgrade_observed(
        &target.repo,
        Privilege::Pkexec,
        mode,
        &mut |l| io.line(l),
        &mut |e| obs.event(e),
    );
    match res {
        Ok(UpgradeOutcome::AlreadyUpToDate) => ok("tout est à jour", json!({ "changes": [] }))
            .with(Effect::Upgrade(record(
                UpgradeOutcomeKind::UpToDate,
                "tout est à jour".into(),
            )))
            .with(Effect::Updated {
                repo: target.repo,
                names: vec![],
            }),
        Ok(UpgradeOutcome::Applied(report)) => {
            let body = upgrade::applied_summary(mode, &upgrade_body(&report.changes));
            ok(
                format!("mise à niveau appliquée : {body}"),
                json!({ "changes": changes_json(&report.changes) }),
            )
            .with(Effect::Upgrade(record(UpgradeOutcomeKind::Applied, body)))
            .with(Effect::Updated {
                repo: target.repo.clone(),
                names: vec![],
            })
            .with(Effect::ReposChanged(vec![target.repo]))
            .with(Effect::SystemChanged)
        }
        Ok(UpgradeOutcome::RolledBack { report, reason }) => {
            let message = format!(
                "Échec de l'application ; retour à la génération précédente ({}).\n{reason}",
                upgrade_body(&report.changes)
            );
            Outcome::new(Finish::RolledBack {
                error: message.clone(),
                data: json!({ "changes": changes_json(&report.changes) }),
            })
            .with(Effect::Upgrade(record(
                UpgradeOutcomeKind::RolledBack,
                message,
            )))
            .with(Effect::SystemChanged)
        }
        Err(Error::Cancelled) => Outcome::new(Finish::Cancelled),
        Err(e) => from_error(&e).with(Effect::Upgrade(record(
            UpgradeOutcomeKind::Failed,
            e.to_string(),
        ))),
    }
}

/// Rôle français → clé.
pub fn parse_role(s: &str) -> Option<Role> {
    match s {
        "system" => Some(Role::System),
        "tracked" => Some(Role::Tracked),
        "detected" => Some(Role::Detected),
        "ignored" => Some(Role::Ignored),
        _ => None,
    }
}
