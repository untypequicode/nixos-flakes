//! Contrat entre le démon (serveur du tableau de bord) et ses clients locaux (CLI,
//! `nixos-flakes open`) : fichier `dashboard.json`, jetons aléatoires, port.
//!
//! Le démon écrit `$XDG_RUNTIME_DIR/nixos-flakes/dashboard.json` (dossier 0700, fichier 0600,
//! écriture atomique) à chaque démarrage du serveur HTTP : `{"url","token","pid"}`. Le jeton
//! (256 bits) authentifie la CLI (`Authorization: Bearer`) et s'échange contre un cookie de
//! session dans le navigateur (`GET /auth?token=…`). Voir `docs/ARCHITECTURE.md` et
//! `docs/adr/0001-*`.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Port par défaut du tableau de bord.
pub const DEFAULT_PORT: u16 = 7319;
/// Variable d'environnement : dossier de la SPA construite (posée par le paquet Nix).
pub const ENV_DASHBOARD_DIR: &str = "NIXOS_FLAKES_DASHBOARD_DIR";

/// Contenu de `dashboard.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardFile {
    /// `http://127.0.0.1:<port>`.
    pub url: String,
    /// Jeton hexadécimal (64 caractères).
    pub token: String,
    /// PID du démon.
    pub pid: u32,
}

/// `$XDG_RUNTIME_DIR/nixos-flakes/dashboard.json` ; `None` sans `XDG_RUNTIME_DIR`.
pub fn file_path() -> Option<PathBuf> {
    file_path_from(std::env::var_os("XDG_RUNTIME_DIR"))
}

fn file_path_from(runtime: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let dir = PathBuf::from(runtime.filter(|v| !v.is_empty())?);
    Some(dir.join("nixos-flakes").join("dashboard.json"))
}

/// Écrit le fichier (dossier créé en 0700, fichier 0600, atomique).
pub fn write_file(path: &Path, info: &DashboardFile) -> Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| Error::Config(format!("{} : dossier parent absent", path.display())))?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| Error::io(dir, e))?;
    // Dossier préexistant : on resserre ses droits.
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| Error::io(dir, e))?;
    let json = serde_json::to_vec_pretty(info).map_err(|e| Error::Config(e.to_string()))?;
    crate::fsutil::write_atomic(path, &json, Some(0o600))
}

/// Lit le fichier ; absent ou invalide : `None`.
pub fn read_file(path: &Path) -> Option<DashboardFile> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Supprime le fichier s'il appartient encore à ce processus (`pid`).
pub fn remove_file(path: &Path, pid: u32) {
    if read_file(path).is_some_and(|f| f.pid == pid) {
        let _ = std::fs::remove_file(path);
    }
}

/// Vrai si un processus `pid` existe encore.
pub fn pid_alive(pid: u32) -> bool {
    pid != 0 && Path::new(&format!("/proc/{pid}")).exists()
}

/// 32 octets aléatoires du noyau (`/dev/urandom`), en hexadécimal (64 caractères).
pub fn random_token() -> Result<String> {
    let mut buf = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .map_err(|e| Error::io("/dev/urandom", e))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// Comparaison en temps constant (pour une même longueur) de deux secrets.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Encodage pour une URL (RFC 3986 : tout sauf `A-Za-z0-9-._~` est échappé).
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Décodage `%XX` (et `+` → espace) ; `None` si une séquence est invalide ou si le résultat
/// n'est pas de l'UTF-8.
pub fn url_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Chemin de redirection après authentification : seulement un chemin relatif de la même
/// origine (`/…`, pas `//…` ni `/\…`), sans caractère de contrôle ; sinon `/`.
pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(n)
            if n.starts_with('/')
                && !n.starts_with("//")
                && !n.starts_with("/\\")
                && !n.contains('\\')
                && !n.chars().any(char::is_control)
                && n.len() <= 2048 =>
        {
            n.to_string()
        }
        _ => "/".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_needs_runtime_dir() {
        assert_eq!(file_path_from(None), None);
        assert_eq!(file_path_from(Some("".into())), None);
        assert_eq!(
            file_path_from(Some("/run/user/1000".into())),
            Some(PathBuf::from("/run/user/1000/nixos-flakes/dashboard.json"))
        );
    }

    #[test]
    fn file_roundtrip_with_strict_modes() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nixos-flakes/dashboard.json");
        let info = DashboardFile {
            url: "http://127.0.0.1:7319".into(),
            token: random_token().unwrap(),
            pid: std::process::id(),
        };
        write_file(&p, &info).unwrap();
        assert_eq!(read_file(&p), Some(info.clone()));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&p), 0o600);
        assert_eq!(mode(p.parent().unwrap()), 0o700);
        remove_file(&p, info.pid + 1);
        assert!(p.exists(), "un autre PID ne supprime pas le fichier");
        remove_file(&p, info.pid);
        assert!(!p.exists());
    }

    #[test]
    fn tokens_are_random_hex() {
        let a = random_token().unwrap();
        let b = random_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert!(constant_time_eq(&a, &a.clone()));
        assert!(!constant_time_eq(&a, &b));
        assert!(!constant_time_eq(&a, &a[..10]));
    }

    #[test]
    fn url_coding_and_next() {
        assert_eq!(url_encode("/jobs/1 2?x=é"), "%2Fjobs%2F1%202%3Fx%3D%C3%A9");
        assert_eq!(url_decode("%2Fjobs%2F1+2").as_deref(), Some("/jobs/1 2"));
        assert_eq!(url_decode("%zz"), None);
        assert_eq!(safe_next(Some("/jobs/3")), "/jobs/3");
        for bad in ["//evil.example", "https://evil", "/\\evil", "jobs", "/a\nb"] {
            assert_eq!(safe_next(Some(bad)), "/", "{bad}");
        }
        assert_eq!(safe_next(None), "/");
    }
}
