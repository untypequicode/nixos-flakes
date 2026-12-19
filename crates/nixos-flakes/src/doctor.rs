//! `nixos-flakes doctor` : diagnostic de l'installation.

use crate::dbus;
use crate::ui::{paint, Style};
use nixos_flakes_core::config::{self, Config, SystemRepo, SystemRepoSource, SYSTEM_REPO_HINT};
use nixos_flakes_core::helper;
use nixos_flakes_core::token::{self, Source};
use std::path::{Path, PathBuf};

/// Gravité d'une ligne du diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

/// Une ligne du diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub level: Level,
    pub name: String,
    pub detail: String,
    pub hint: Option<String>,
}

impl Check {
    fn new(level: Level, name: &str, detail: impl Into<String>, hint: Option<&str>) -> Self {
        Check {
            level,
            name: name.to_string(),
            detail: detail.into(),
            hint: hint.map(str::to_string),
        }
    }
}

/// Dossiers où chercher un programme : `PATH` puis les emplacements NixOS usuels.
fn search_dirs(path_var: Option<&str>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var
        .unwrap_or_default()
        .split(':')
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .collect();
    for extra in ["/run/wrappers/bin", "/run/current-system/sw/bin"] {
        let p = PathBuf::from(extra);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs
}

/// Premier exécutable nommé `name` dans `dirs`.
fn find_program(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    dirs.iter().map(|d| d.join(name)).find(|p| {
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

fn tool_check(name: &str, dirs: &[PathBuf], missing: Level, hint: &str) -> Check {
    match find_program(name, dirs) {
        Some(p) => Check::new(Level::Ok, name, p.display().to_string(), None),
        None => Check::new(missing, name, "introuvable", Some(hint)),
    }
}

fn token_check(source: &Source) -> Check {
    let name = "jeton GitHub";
    match source {
        Source::Fichier(p) => Check::new(
            Level::Ok,
            name,
            format!("fichier géré par Nix ({})", p.display()),
            None,
        ),
        Source::Interface => Check::new(Level::Ok, name, "enregistré dans l'interface", None),
        Source::Systeme {
            path,
            lisible: true,
        } => Check::new(
            Level::Ok,
            name,
            format!("fichier système ({})", path.display()),
            None,
        ),
        Source::Systeme {
            path,
            lisible: false,
        } => Check::new(
            Level::Warn,
            name,
            format!("{} existe mais n'est pas lisible", path.display()),
            Some("rendez le fichier lisible (chmod 640, groupe users) ou enregistrez un jeton dans l'interface."),
        ),
        Source::Aucun => Check::new(
            Level::Warn,
            name,
            "absent (limite de requêtes GitHub anonyme)",
            Some("enregistrez un jeton dans l'interface, ou configurez access-tokens dans nix.conf."),
        ),
    }
}

/// Contexte des contrôles du dépôt système (injectable pour les tests).
struct RepoCtx {
    /// Utilisateur courant.
    uid: u32,
    hostname: Option<String>,
}

impl RepoCtx {
    fn current() -> Self {
        use std::os::unix::fs::MetadataExt;
        RepoCtx {
            uid: std::fs::metadata("/proc/self").map_or(u32::MAX, |m| m.uid()),
            hostname: std::fs::read_to_string("/proc/sys/kernel/hostname")
                .ok()
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty()),
        }
    }
}

/// Nom d'utilisateur pour un uid (`/etc/passwd`), sinon l'uid.
fn user_name(uid: u32) -> String {
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|p| {
            p.lines().find_map(|l| {
                let mut f = l.split(':');
                let name = f.next()?;
                let id: u32 = f.nth(1)?.parse().ok()?;
                (id == uid).then(|| name.to_string())
            })
        })
        .unwrap_or_else(|| format!("uid {uid}"))
}

/// Contrôles du dépôt système résolu (`system`), du défaut système hors
/// configuration utilisateur (`default`) et de leur cohérence.
fn repo_checks(
    system: Option<&SystemRepo>,
    default: Option<&SystemRepo>,
    ctx: &RepoCtx,
) -> Vec<Check> {
    use std::os::unix::fs::MetadataExt;
    let Some(sys) = system else {
        return vec![Check::new(
            Level::Warn,
            "dépôt système",
            "non défini",
            Some(SYSTEM_REPO_HINT),
        )];
    };
    let repo = sys.path.as_path();
    if !repo.is_dir() {
        return vec![Check::new(
            Level::Fail,
            "dépôt système",
            format!(
                "{} n'existe pas ({})",
                repo.display(),
                sys.source.label()
            ),
            Some("corrigez-le avec « nixos-flakes set-system <dossier> » (ou `services.nixos-flakes.flakePath`)."),
        )];
    }
    let attr_note = sys
        .attr
        .as_deref()
        .map_or_else(String::new, |a| format!(", configuration {a}"));
    let mut v = vec![Check::new(
        Level::Ok,
        "dépôt système",
        format!("{} ({}{attr_note})", repo.display(), sys.source.label()),
        None,
    )];
    let flake = repo.join("flake.nix");
    if flake.is_file() {
        v.push(Check::new(
            Level::Ok,
            "flake du dépôt système",
            "flake.nix présent",
            None,
        ));
    } else {
        v.push(Check::new(
            Level::Fail,
            "flake du dépôt système",
            format!("pas de flake.nix dans {}", repo.display()),
            Some("le dépôt système doit être un flake (flake.nix à sa racine)."),
        ));
    }

    // Git : facultatif, mais nécessaire à `sync` et `update --commit`.
    match nixos_flakes_core::git::state(repo) {
        Ok(g) if g.is_repo => v.push(Check::new(
            Level::Ok,
            "git du dépôt système",
            format!(
                "dépôt git ({})",
                g.branch.as_deref().unwrap_or("HEAD détachée")
            ),
            None,
        )),
        Ok(_) => v.push(Check::new(
            Level::Warn,
            "git du dépôt système",
            "pas un dépôt git : « sync » et « update --commit » sont indisponibles",
            Some("facultatif ; « git init » dans le dossier active le suivi."),
        )),
        Err(e) => v.push(Check::new(
            Level::Warn,
            "git du dépôt système",
            e.to_string(),
            None,
        )),
    }

    // Propriétaire : conditionne l'élévation de privilèges.
    if let Ok(meta) = std::fs::metadata(repo) {
        let owner = meta.uid();
        if owner == ctx.uid || ctx.uid == 0 {
            v.push(Check::new(
                Level::Ok,
                "propriétaire du dépôt",
                if owner == ctx.uid {
                    "votre utilisateur : mise à jour, validation et synchronisation sans élévation (seule l'application passe par l'assistant privilégié)".to_string()
                } else {
                    format!("{} (vous êtes root)", user_name(owner))
                },
                None,
            ));
        } else if ctx.uid != 0 && is_writable(repo) {
            // Configuration par défaut du module (`/etc/nixos` à root, ACL de
            // `systemRepo.owner` et `safe.directory`) : rien à signaler.
            v.push(Check::new(
                Level::Ok,
                "propriétaire du dépôt",
                format!(
                    "{} ; votre utilisateur peut y écrire (ACL, par exemple celle de `services.nixos-flakes.systemRepo.owner`)",
                    user_name(owner)
                ),
                None,
            ));
        } else {
            v.push(Check::new(
                Level::Warn,
                "propriétaire du dépôt",
                format!(
                    "{} (pas votre utilisateur) : git et nix peuvent refuser le dépôt, et l'écriture de flake.lock demande une élévation",
                    user_name(owner)
                ),
                Some(format!(
                    "ajoutez `services.nixos-flakes.systemRepo.owner = \"<utilisateur>\";` (avec `flakePath`/`systemRepo.path` = {}) ou changez le propriétaire : sudo chown -R $USER {}",
                    repo.display(),
                    repo.display()
                ).as_str()),
            ));
        }
    }

    // Écriture : `nix flake update` écrit flake.lock par fichier temporaire puis renommage,
    // il faut donc pouvoir créer des fichiers dans le dossier (ACL et masque compris).
    if ctx.uid != 0 {
        if is_writable(repo) {
            v.push(Check::new(
                Level::Ok,
                "écriture dans le dépôt système",
                "votre utilisateur peut créer des fichiers dans le dépôt",
                None,
            ));
        } else {
            v.push(Check::new(
                Level::Fail,
                "écriture dans le dépôt système",
                format!(
                    "impossible de créer des fichiers dans {} (droits ou masque d'ACL) : la mise à jour et la mise à niveau automatique échoueront",
                    repo.display()
                ),
                Some(format!(
                    "définissez `services.nixos-flakes.systemRepo.owner = \"<utilisateur>\";` (l'ACL posée inclut le masque `m::rwX`) puis reconstruisez, ou corrigez à la main : sudo setfacl -R -m u:$USER:rwX,m::rwX {} ; « getfacl {} » montre le masque.",
                    repo.display(),
                    repo.display()
                ).as_str()),
            ));
        }
    }

    // Configuration nixosConfigurations.<attr ou nom d'hôte> : repérée dans flake.nix
    // (une évaluation de nix serait lente et peut télécharger les inputs).
    let wanted = sys.attr.clone().or_else(|| ctx.hostname.clone());
    if let Some(name) = wanted {
        let text = std::fs::read_to_string(&flake).unwrap_or_default();
        if text.contains(&name) {
            v.push(Check::new(
                Level::Ok,
                "configuration NixOS",
                format!("« {name} » mentionnée dans flake.nix"),
                None,
            ));
        } else if flake.is_file() {
            v.push(Check::new(
                Level::Warn,
                "configuration NixOS",
                format!("« {name} » introuvable dans flake.nix (non vérifiable sans évaluer le flake)"),
                Some(format!(
                    "vérifiez avec : nix eval {}#nixosConfigurations --apply builtins.attrNames ; sinon indiquez la bonne avec « nixos-flakes set-system {} --attr <nom> ».",
                    repo.display(),
                    repo.display()
                ).as_str()),
            ));
        }
    }

    // Cohérence entre la configuration utilisateur et le défaut système.
    if sys.source == SystemRepoSource::UserConfig {
        if let Some(def) = default {
            let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
            if canon(&def.path) != canon(&sys.path) {
                v.push(Check::new(
                    Level::Warn,
                    "cohérence du dépôt système",
                    format!(
                        "la configuration utilisateur ({}) diffère du défaut {} ({}) : la CLI et le tableau de bord mettent à jour le premier, mais l'assistant privilégié (application, mise à niveau automatique) applique toujours le second",
                        sys.path.display(),
                        def.source.label(),
                        def.path.display()
                    ),
                    Some(format!(
                        "alignez-les : « nixos-flakes set-system {} » ou `services.nixos-flakes.flakePath`.",
                        def.path.display()
                    ).as_str()),
                ));
            } else if def.attr.is_some() && sys.attr != def.attr {
                v.push(Check::new(
                    Level::Warn,
                    "cohérence du dépôt système",
                    format!(
                        "la configuration utilisée diffère du défaut système ({})",
                        def.attr.as_deref().unwrap_or_default()
                    ),
                    Some("alignez `system_attr` (ou « set-system --attr ») et `services.nixos-flakes.flakeAttr`."),
                ));
            }
        }
    }
    v
}

/// Vrai si l'utilisateur courant peut créer des fichiers dans `dir` (`access(W_OK|X_OK)`,
/// qui tient compte des ACL et de leur masque).
fn is_writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` est une chaîne C valide pendant l'appel.
    unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// Assistant privilégié : chemin résolu et exécutable.
fn helper_check(resolved: Result<PathBuf, String>) -> Check {
    use std::os::unix::fs::PermissionsExt;
    let name = "assistant privilégié";
    match resolved {
        Ok(p) if std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) => {
            Check::new(Level::Ok, name, p.display().to_string(), None)
        }
        Ok(p) => Check::new(
            Level::Fail,
            name,
            format!("{} absent ou non exécutable", p.display()),
            Some("reconstruisez le système (le chemin vient de /etc/nixos-flakes/config.toml ou de NIXOS_FLAKES_HELPER)."),
        ),
        Err(e) => Check::new(Level::Fail, name, e.lines().next().unwrap_or_default().to_string(), Some(helper::HELPER_HINT)),
    }
}

/// Vrai si `p` est setuid root (pkexec ne peut élever les droits qu'ainsi).
fn is_setuid_root(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o4000 != 0)
}

/// pkexec trouvé mais sans le bit setuid root : toute élévation par pkexec échoue (NixOS 26.11
/// n'installe plus l'enveloppe `/run/wrappers/bin/pkexec` par défaut).
fn pkexec_setuid_check(p: &Path) -> Option<Check> {
    (!is_setuid_root(p)).then(|| {
        Check::new(
            Level::Fail,
            "pkexec setuid",
            format!("{} n'est pas setuid root : pkexec ne peut pas élever les droits", p.display()),
            Some("activez `security.polkit.enablePkexecWrapper = true;` (le module NixOS de nixos-flakes le fait) puis reconstruisez."),
        )
    })
}

/// Politique polkit de l'assistant.
fn polkit_check(policy: &Path) -> Check {
    if policy.is_file() {
        Check::new(
            Level::Ok,
            "politique polkit",
            policy.display().to_string(),
            None,
        )
    } else {
        Check::new(
            Level::Warn,
            "politique polkit",
            format!("{} absente : pkexec demandera le mot de passe administrateur générique", policy.display()),
            Some("ajoutez le paquet à environment.systemPackages avec security.polkit.enable (le module NixOS le fait)."),
        )
    }
}

/// Zone de notification (StatusNotifierWatcher) sur le bus de session.
fn tray_check(present: Result<bool, String>) -> Check {
    let name = "zone de notification";
    match present {
        Ok(true) => Check::new(Level::Ok, name, "StatusNotifierWatcher présent", None),
        Ok(false) => Check::new(
            Level::Warn,
            name,
            "pas de zone de notification ; le tableau de bord reste accessible via nixos-flakes open",
            None,
        ),
        Err(e) => Check::new(Level::Warn, name, e, None),
    }
}

/// Exécute tous les contrôles.
pub fn run(config_path: &Path) -> Vec<Check> {
    let dirs = search_dirs(std::env::var("PATH").ok().as_deref());
    let mut checks = vec![
        tool_check(
            "nix",
            &dirs,
            Level::Fail,
            "installez Nix (https://nixos.org/download).",
        ),
        tool_check(
            "git",
            &dirs,
            Level::Fail,
            "installez git (nécessaire à la lecture des flakes et à la synchronisation).",
        ),
    ];
    let pkexec = find_program("pkexec", &dirs);
    let has_sudo = find_program("sudo", &dirs).is_some();
    if let Some(c) = pkexec.as_deref().and_then(pkexec_setuid_check) {
        checks.push(c);
    }
    let has_pkexec = pkexec.as_deref().is_some_and(is_setuid_root);
    checks.push(match (has_pkexec, has_sudo) {
        (true, true) => Check::new(Level::Ok, "pkexec / sudo", "pkexec et sudo présents", None),
        (true, false) => Check::new(
            Level::Ok,
            "pkexec / sudo",
            "pkexec présent (sudo absent : « --sudo » indisponible)",
            None,
        ),
        (false, true) => Check::new(
            Level::Warn,
            "pkexec / sudo",
            "sudo présent, pkexec absent",
            Some("utilisez « --sudo » avec apply/upgrade, ou installez polkit."),
        ),
        (false, false) => Check::new(
            Level::Fail,
            "pkexec / sudo",
            "ni pkexec ni sudo",
            Some(
                "l'élévation de privilèges est nécessaire à « apply » : installez polkit ou sudo.",
            ),
        ),
    });
    checks.push(helper_check(
        helper::helper_path().map_err(|e| e.to_string()),
    ));
    checks.push(polkit_check(Path::new(helper::POLKIT_POLICY)));
    checks.push(tool_check(
        "notify-send",
        &dirs,
        Level::Warn,
        "installez libnotify pour les notifications de bureau (facultatif).",
    ));

    match Config::load(config_path) {
        Ok(config) => {
            checks.push(Check::new(
                Level::Ok,
                "configuration",
                format!("{} lisible", config_path.display()),
                None,
            ));
            checks.extend(repo_checks(
                config.system_repo_resolved().as_ref(),
                config::default_system_repo().as_ref(),
                &RepoCtx::current(),
            ));
        }
        Err(e) => checks.push(Check::new(
            Level::Fail,
            "configuration",
            e.to_string(),
            Some("corrigez ou supprimez le fichier de configuration (--config pour en choisir un autre)."),
        )),
    }

    checks.push(token_check(&token::source()));

    checks.push(daemon_check(
        dbus::daemon_running(),
        crate::client::Client::connect().map(|c| c.base_url().to_string()),
    ));
    checks.push(tray_check(dbus::sni_watcher_present()));
    checks
}

/// Démon : nom de bus tenu et tableau de bord (HTTP) joignable.
fn daemon_check(running: Result<bool, String>, dashboard: Option<String>) -> Check {
    match (running, dashboard) {
        (_, Some(url)) => Check::new(
            Level::Ok,
            "démon",
            format!("joignable, tableau de bord sur {url}"),
            None,
        ),
        (Ok(true), None) => Check::new(
            Level::Warn,
            "démon",
            "lancé, mais son tableau de bord ne répond pas (port occupé ?)",
            Some("« journalctl --user -u nixos-flakes-daemon » donne la cause ; changez dashboard_port si le port est pris."),
        ),
        (Ok(false), None) => Check::new(
            Level::Warn,
            "démon",
            "non lancé",
            Some("lancez « nixos-flakes daemon » (ou activez le service de session du module NixOS)."),
        ),
        (Err(e), None) => Check::new(
            Level::Warn,
            "démon",
            e,
            Some("lancez « nixos-flakes daemon » (ou activez le service de session du module NixOS)."),
        ),
    }
}

/// Vrai si une ligne est en échec (code de sortie 1).
pub fn has_failure(checks: &[Check]) -> bool {
    checks.iter().any(|c| c.level == Level::Fail)
}

/// Texte du diagnostic ; `quiet` ne garde que les avertissements et échecs.
pub fn render(checks: &[Check], color: bool, quiet: bool) -> String {
    let mut out = String::new();
    for c in checks {
        if quiet && c.level == Level::Ok {
            continue;
        }
        let (mark, style) = match c.level {
            Level::Ok => ("✓", Style::Green),
            Level::Warn => ("⚠", Style::Yellow),
            Level::Fail => ("✗", Style::Red),
        };
        out.push_str(&format!(
            "{} {} : {}\n",
            paint(mark, style, color),
            c.name,
            c.detail
        ));
        if let Some(h) = &c.hint {
            if c.level != Level::Ok {
                out.push_str(&format!("    piste : {h}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_in_given_dirs() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("outil");
        std::fs::write(&f, "#!/bin/sh\n").unwrap();
        let dirs = vec![d.path().to_path_buf()];
        assert_eq!(find_program("outil", &dirs), None, "non exécutable");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program("outil", &dirs), Some(f));
        assert_eq!(find_program("absent", &dirs), None);
    }

    fn sys(path: &Path, source: SystemRepoSource, attr: Option<&str>) -> SystemRepo {
        SystemRepo {
            path: path.to_path_buf(),
            attr: attr.map(Into::into),
            source,
        }
    }

    fn ctx(uid: u32) -> RepoCtx {
        RepoCtx {
            uid,
            hostname: Some("machine".into()),
        }
    }

    fn my_uid() -> u32 {
        RepoCtx::current().uid
    }

    #[test]
    fn repo_checks_levels() {
        let none = repo_checks(None, None, &ctx(1000));
        assert_eq!(none[0].level, Level::Warn);
        assert!(none[0].hint.as_deref().unwrap().contains("set-system"));
        let d = tempfile::tempdir().unwrap();
        let missing = sys(&d.path().join("x"), SystemRepoSource::UserConfig, None);
        assert_eq!(
            repo_checks(Some(&missing), None, &ctx(1000))[0].level,
            Level::Fail
        );
        let here = sys(d.path(), SystemRepoSource::UserConfig, None);
        let c = repo_checks(Some(&here), None, &ctx(my_uid()));
        assert_eq!(c[1].level, Level::Fail, "pas de flake.nix");
        std::fs::write(
            d.path().join("flake.nix"),
            "{ nixosConfigurations.machine = 1; }",
        )
        .unwrap();
        let c = repo_checks(Some(&here), None, &ctx(my_uid()));
        assert!(!has_failure(&c), "{c:?}");
        // propriétaire = utilisateur courant : pas d'avertissement de droits ; git absent = ⚠ informatif
        assert!(c
            .iter()
            .any(|x| x.name == "propriétaire du dépôt" && x.level == Level::Ok));
        assert!(c
            .iter()
            .any(|x| x.name == "configuration NixOS" && x.level == Level::Ok));
    }

    #[test]
    fn repo_checks_foreign_owner_and_missing_attr_warn() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("flake.nix"), "{}").unwrap();
        let here = sys(d.path(), SystemRepoSource::Env, Some("laptop"));
        // un autre uid que le propriétaire réel et non root
        let other = if my_uid() == 4242 { 4243 } else { 4242 };
        let owner_check = |c: &[Check]| {
            c.iter()
                .find(|x| x.name == "propriétaire du dépôt")
                .unwrap()
                .clone()
        };
        // Accessible en écriture (cas de l'ACL `systemRepo.owner` sur un dépôt root) : ✓.
        let c = repo_checks(Some(&here), None, &ctx(other));
        assert_eq!(owner_check(&c).level, Level::Ok, "{c:?}");
        let cfg = c.iter().find(|x| x.name == "configuration NixOS").unwrap();
        assert_eq!(cfg.level, Level::Warn);
        assert!(cfg.detail.contains("laptop"));
        // Ni propriétaire ni droit d'écriture : ⚠ avec piste.
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let writable = is_writable(d.path());
        let c = repo_checks(Some(&here), None, &ctx(other));
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        if writable {
            return; // root : les droits ne s'appliquent pas
        }
        let owner = owner_check(&c);
        assert_eq!(owner.level, Level::Warn);
        assert!(owner
            .hint
            .as_deref()
            .unwrap()
            .contains(&d.path().display().to_string()));
    }

    #[test]
    fn repo_checks_flag_user_vs_default_mismatch() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        for d in [&a, &b] {
            std::fs::write(d.path().join("flake.nix"), "machine").unwrap();
        }
        let user = sys(a.path(), SystemRepoSource::UserConfig, None);
        let def = sys(b.path(), SystemRepoSource::SystemDefault, None);
        let c = repo_checks(Some(&user), Some(&def), &ctx(my_uid()));
        assert!(c
            .iter()
            .any(|x| x.name == "cohérence du dépôt système" && x.level == Level::Warn));
        let same = sys(a.path(), SystemRepoSource::SystemDefault, None);
        let c = repo_checks(Some(&user), Some(&same), &ctx(my_uid()));
        assert!(!c.iter().any(|x| x.name == "cohérence du dépôt système"));
    }

    #[test]
    fn render_marks_and_hints() {
        let checks = vec![
            Check::new(Level::Ok, "a", "bon", None),
            Check::new(Level::Fail, "b", "cassé", Some("réparez")),
        ];
        let text = render(&checks, false, false);
        assert!(text.contains("✓ a : bon"));
        assert!(text.contains("✗ b : cassé\n    piste : réparez"));
        assert!(!render(&checks, false, true).contains("✓"));
        assert!(has_failure(&checks));
    }

    #[test]
    fn pkexec_without_setuid_fails() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("pkexec");
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let c = pkexec_setuid_check(&p).expect("non setuid");
        assert_eq!(c.level, Level::Fail);
        assert!(c.hint.as_deref().unwrap().contains("enablePkexecWrapper"));
        assert!(!is_setuid_root(&p));
    }

    #[test]
    fn token_levels() {
        assert_eq!(token_check(&Source::Aucun).level, Level::Warn);
        assert_eq!(token_check(&Source::Interface).level, Level::Ok);
    }

    #[test]
    fn helper_polkit_and_tray_checks() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let h = d.path().join("nixos-flakes-helper");
        assert_eq!(helper_check(Ok(h.clone())).level, Level::Fail);
        std::fs::write(&h, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&h, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(helper_check(Ok(h.clone())).level, Level::Ok);
        let err = helper_check(Err("introuvable\npiste : x".into()));
        assert_eq!(
            (err.level, err.detail.as_str()),
            (Level::Fail, "introuvable")
        );
        assert_eq!(
            polkit_check(&d.path().join("absent.policy")).level,
            Level::Warn
        );
        assert_eq!(polkit_check(&h).level, Level::Ok);
        let none = tray_check(Ok(false));
        assert_eq!(none.level, Level::Warn);
        assert!(none.detail.contains("nixos-flakes open"));
        assert_eq!(tray_check(Ok(true)).level, Level::Ok);
    }

    #[test]
    fn unwritable_repo_fails_with_hint() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("flake.nix"), "{}").unwrap();
        assert!(is_writable(d.path()));
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        if is_writable(d.path()) {
            return; // root : les droits ne s'appliquent pas
        }
        let here = sys(d.path(), SystemRepoSource::UserConfig, None);
        let c = repo_checks(Some(&here), None, &ctx(my_uid()));
        std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let w = c
            .iter()
            .find(|x| x.name == "écriture dans le dépôt système")
            .unwrap();
        assert_eq!(w.level, Level::Fail);
        assert!(w.hint.as_deref().unwrap().contains("m::rwX"));
    }
}
