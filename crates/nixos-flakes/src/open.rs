//! `nixos-flakes open` : ouvre le tableau de bord dans le navigateur ; lancement détaché du
//! navigateur et d'un terminal (partagé avec le démon).

use crate::client::Client;
use crate::commands::CmdResult;
use crate::failure::Failure;
use crate::ui::info;
use nixos_flakes_core::config::Config;
use nixos_flakes_core::dashboard;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

/// Attente maximale du démarrage du démon.
const START_WAIT: Duration = Duration::from_secs(10);

/// Cherche `name` dans le `PATH` des programmes de bureau (voir `desktop_path`).
pub fn which(name: &str) -> Option<PathBuf> {
    let path = desktop_path(
        std::env::var_os("PATH"),
        std::env::var_os("HOME"),
        user_name(),
    );
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// `PATH` des programmes de bureau lancés (navigateur, terminal) : celui du processus, complété
/// des profils de l'utilisateur. Le service du démon a un `PATH` restreint (paquets du module) :
/// sans cela, `xdg-open` trouve bien le `.desktop` du navigateur (home-manager) mais pas son
/// exécutable, et n'ouvre rien.
fn desktop_path(
    current: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
    user: Option<String>,
) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = current
        .as_deref()
        .map(|p| std::env::split_paths(p).collect())
        .unwrap_or_default();
    let mut extra: Vec<PathBuf> = Vec::new();
    if let Some(h) = home.filter(|h| !h.is_empty()) {
        let h = PathBuf::from(h);
        extra.push(h.join(".nix-profile/bin"));
        extra.push(h.join(".local/state/nix/profile/bin"));
        extra.push(h.join(".local/bin"));
    }
    if let Some(u) = user {
        extra.push(PathBuf::from(format!("/etc/profiles/per-user/{u}/bin")));
    }
    extra.push(PathBuf::from("/nix/var/nix/profiles/default/bin"));
    extra.push(PathBuf::from("/run/wrappers/bin"));
    extra.push(PathBuf::from("/run/current-system/sw/bin"));
    for d in extra {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// Nom de l'utilisateur courant (`USER`, sinon `LOGNAME`).
fn user_name() -> Option<String> {
    ["USER", "LOGNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// Chemin de `program` dans `path` (un nom sans `/`), sinon `program` tel quel.
fn resolve_in(program: &str, path: &std::ffi::OsStr) -> PathBuf {
    if program.contains('/') {
        return PathBuf::from(program);
    }
    std::env::split_paths(path)
        .map(|d| d.join(program))
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(program))
}

/// Lance un programme détaché (groupe de processus propre, entrées/sorties nulles) ; le
/// processus est récolté par un fil dédié.
fn spawn_detached(program: &str, args: &[String], cwd: Option<&Path>) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let path = desktop_path(
        std::env::var_os("PATH"),
        std::env::var_os("HOME"),
        user_name(),
    );
    let mut cmd = Command::new(resolve_in(program, &path));
    cmd.args(args)
        .env("PATH", &path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("impossible de lancer « {program} » : {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Ouvre `url` avec `browser_command` (découpée comme un shell, sans shell ; l'URL en
/// dernier argument), sinon `xdg-open`. Renvoie le programme lancé.
pub fn launch_browser(url: &str, browser_command: Option<&str>) -> Result<String, String> {
    let (program, mut args) = match browser_command.filter(|c| !c.trim().is_empty()) {
        Some(c) => {
            let mut words =
                shell_words::split(c).map_err(|e| format!("browser_command illisible : {e}"))?;
            if words.is_empty() {
                return Err("browser_command est vide".into());
            }
            let p = words.remove(0);
            (p, words)
        }
        None => ("xdg-open".to_string(), Vec::new()),
    };
    args.push(url.to_string());
    spawn_detached(&program, &args, None)?;
    Ok(program)
}

/// Ouvre un terminal dans `dir` : `xdg-terminal-exec`, sinon `$TERMINAL`, sinon un terminal
/// courant trouvé dans le `PATH`. Renvoie le programme lancé.
pub fn launch_terminal(dir: &Path) -> Result<String, String> {
    let mut candidates: Vec<String> = vec!["xdg-terminal-exec".into()];
    if let Ok(t) = std::env::var("TERMINAL") {
        if !t.trim().is_empty() {
            candidates.push(t);
        }
    }
    candidates.extend(
        [
            "foot",
            "kitty",
            "alacritty",
            "wezterm",
            "ghostty",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "xterm",
        ]
        .map(String::from),
    );
    for c in candidates {
        let found = if c.contains('/') {
            Path::new(&c).is_file().then(|| PathBuf::from(&c))
        } else {
            which(&c)
        };
        if let Some(p) = found {
            let program = p.to_string_lossy().into_owned();
            spawn_detached(&program, &[], Some(dir))?;
            return Ok(c);
        }
    }
    Err("aucun terminal trouvé (ni xdg-terminal-exec, ni $TERMINAL, ni terminal courant)".into())
}

/// URL d'ouverture : `<url>/auth?token=<code>&next=<page>`.
pub fn auth_url(base: &str, code: &str, page: &str) -> String {
    format!(
        "{base}/auth?token={}&next={}",
        dashboard::url_encode(code),
        dashboard::url_encode(&dashboard::safe_next(Some(page)))
    )
}

/// Client du démon ; le démarre (`systemctl --user start`) s'il ne répond pas.
fn client_or_start() -> Result<Client, Failure> {
    if let Some(c) = Client::connect() {
        return Ok(c);
    }
    info("Démarrage du démon nixos-flakes…");
    let started = Command::new("systemctl")
        .args(["--user", "start", "nixos-flakes-daemon"])
        .stdin(Stdio::null())
        .status();
    let deadline = Instant::now() + START_WAIT;
    while Instant::now() < deadline {
        if let Some(c) = Client::connect() {
            return Ok(c);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let detail = match started {
        Ok(s) if s.success() => "le démon ne répond pas".to_string(),
        Ok(s) => format!("« systemctl --user start nixos-flakes-daemon » a échoué ({s})"),
        Err(e) => format!("systemctl introuvable : {e}"),
    };
    Err(Failure::new(format!("tableau de bord injoignable : {detail}")).with_hint(
        "activez services.nixos-flakes.enable (service utilisateur nixos-flakes-daemon), ou lancez « nixos-flakes daemon » ; « journalctl --user -u nixos-flakes-daemon » montre ses erreurs.",
    ))
}

/// `nixos-flakes open [--job ID] [--page CHEMIN]`.
pub fn open_cmd(config: &Config, job: Option<&str>, page: Option<&str>) -> CmdResult {
    let page = match (job, page) {
        (Some(id), _) => {
            if !nixos_flakes_core::jobs::valid_id(id) {
                return Err(
                    Failure::new(format!("identifiant de job invalide : {id}")).with_code(2)
                );
            }
            format!("/jobs/{id}")
        }
        (None, Some(p)) if p.starts_with('/') => p.to_string(),
        (None, Some(p)) => format!("/{p}"),
        (None, None) => "/".to_string(),
    };
    let client = client_or_start()?;
    let code = client
        .post_json("/api/auth/code", &serde_json::json!({}))
        .map_err(Failure::from)?
        .get("code")
        .and_then(|c| c.as_str())
        .map(str::to_string)
        .ok_or_else(|| Failure::new("réponse inattendue du démon (code d'ouverture)"))?;
    let url = auth_url(client.base_url(), &code, &page);
    let program = launch_browser(&url, config.browser_command.as_deref()).map_err(|e| {
        Failure::new(e).with_hint(
            "installez xdg-utils (xdg-open) ou réglez browser_command (tableau de bord, Réglages).",
        )
    })?;
    info(&format!(
        "Tableau de bord ouvert avec {program} : {}{page}",
        client.base_url()
    ));
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_path_adds_user_profiles_after_current() {
        let p = desktop_path(
            Some("/nix/store/x-git/bin:/run/current-system/sw/bin".into()),
            Some("/home/alice".into()),
            Some("alice".into()),
        );
        let dirs: Vec<PathBuf> = std::env::split_paths(&p).collect();
        assert_eq!(dirs[0], PathBuf::from("/nix/store/x-git/bin"));
        assert!(dirs.contains(&PathBuf::from("/etc/profiles/per-user/alice/bin")));
        assert!(dirs.contains(&PathBuf::from("/home/alice/.nix-profile/bin")));
        // Pas de doublon pour un dossier déjà présent.
        let sw = dirs
            .iter()
            .filter(|d| d.as_path() == Path::new("/run/current-system/sw/bin"))
            .count();
        assert_eq!(sw, 1);
    }

    #[test]
    fn auth_url_encodes_code_and_page() {
        assert_eq!(
            auth_url("http://127.0.0.1:7319", "abc", "/jobs/1-2"),
            "http://127.0.0.1:7319/auth?token=abc&next=%2Fjobs%2F1-2"
        );
        assert_eq!(
            auth_url("http://x", "c", "//evil"),
            "http://x/auth?token=c&next=%2F"
        );
    }

    #[test]
    fn browser_command_is_split_without_shell() {
        assert!(launch_browser("http://x", Some("'non fermé")).is_err());
        assert!(launch_browser("http://x", Some("/nonexistent/navigateur --flag")).is_err());
    }
}
