//! Fichiers statiques de la SPA (dossier `NIXOS_FLAKES_DASHBOARD_DIR`), repli SPA sur
//! `index.html`, page d'attente quand le tableau de bord n'est pas installé.

use super::error::ApiError;
use axum::extract::State;
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Cache des fichiers à empreinte de Nuxt (`_nuxt/*`).
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// Dossier de la SPA construite (`None` : non installée).
#[derive(Debug, Clone, Default)]
pub struct Assets {
    dir: Option<PathBuf>,
}

impl Assets {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Assets { dir }
    }

    /// Dossier de `NIXOS_FLAKES_DASHBOARD_DIR`.
    pub fn from_env() -> Self {
        Assets::new(
            std::env::var_os(nixos_flakes_core::dashboard::ENV_DASHBOARD_DIR)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        )
    }

    /// Dossier utilisable (contient `index.html`).
    pub fn installed(&self) -> Option<&Path> {
        self.dir
            .as_deref()
            .filter(|d| d.join("index.html").is_file())
    }
}

/// Page HTML minimale (français), sans script ni ressource externe.
pub fn page(title: &str, body: &str) -> String {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    format!(
        "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{} · Gestion des flakes</title><style>body{{font-family:system-ui,sans-serif;max-width:40rem;margin:4rem auto;padding:0 1rem;line-height:1.5;color:#222}}@media (prefers-color-scheme:dark){{body{{background:#16181d;color:#ddd}}}}code{{background:rgba(127,127,127,.15);padding:.1em .3em;border-radius:3px}}</style></head><body><h1>{}</h1><p>{}</p></body></html>",
        esc(title),
        esc(title),
        esc(body)
    )
}

/// Page affichée quand la SPA n'est pas installée.
fn placeholder() -> Response {
    let mut r = Html(page(
        "Tableau de bord non installé",
        "Le démon nixos-flakes fonctionne et son API répond, mais l'interface web n'est pas installée (NIXOS_FLAKES_DASHBOARD_DIR absent ou vide). Elle sera fournie par le paquet Nix.",
    ))
    .into_response();
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// Type MIME d'après l'extension.
pub fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Chemin relatif sûr à partir du chemin de l'URL (décodé ; `..`, segments cachés, `\` et
/// caractères de contrôle refusés). `None` : refusé.
pub fn safe_relative(uri_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode(uri_path)?;
    let mut out = PathBuf::new();
    for seg in decoded.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg.starts_with('.') || seg.contains('\\') || seg.chars().any(char::is_control) {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

async fn file_response(path: &Path, cache: &'static str) -> Option<Response> {
    let bytes = tokio::fs::read(path).await.ok()?;
    let mut r = (StatusCode::OK, bytes).into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(path)),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    Some(r)
}

/// Repli du routeur : fichiers statiques et SPA ; `/api/…` inconnu → 404 JSON.
pub async fn serve(State(assets): State<Arc<Assets>>, method: Method, uri: Uri) -> Response {
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        return ApiError::not_found(format!("route inconnue : {path}")).into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return ApiError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "méthode non autorisée",
            None,
        )
        .into_response();
    }
    let Some(dir) = assets.installed() else {
        return placeholder();
    };
    let Some(rel) = safe_relative(path) else {
        return ApiError::not_found("chemin refusé").into_response();
    };
    let nuxt = rel.starts_with("_nuxt");
    if !rel.as_os_str().is_empty() {
        let full = dir.join(&rel);
        if full.is_file() {
            let cache = if nuxt { IMMUTABLE } else { "no-cache" };
            if let Some(r) = file_response(&full, cache).await {
                return r;
            }
        }
        if nuxt {
            return ApiError::not_found("fichier introuvable").into_response();
        }
    }
    file_response(&dir.join("index.html"), "no-cache")
        .await
        .unwrap_or_else(placeholder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_are_sanitized() {
        assert_eq!(safe_relative("/"), Some(PathBuf::new()));
        assert_eq!(
            safe_relative("/_nuxt/a%20b.js"),
            Some(PathBuf::from("_nuxt/a b.js"))
        );
        for bad in [
            "/../etc/passwd",
            "/%2e%2e/x",
            "/.env",
            "/a\\b",
            "/%00",
            "/%zz",
        ] {
            assert_eq!(safe_relative(bad), None, "{bad}");
        }
    }

    #[test]
    fn content_types() {
        assert_eq!(
            content_type(Path::new("x.js")),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type(Path::new("x.SVG")), "image/svg+xml");
        assert_eq!(content_type(Path::new("x")), "application/octet-stream");
    }
}
