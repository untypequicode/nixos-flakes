//! Protection du serveur local (ADR 0001) : jeton et session, `Host` (rebinding DNS),
//! `Origin` et `Content-Type` des requêtes modifiantes, en-têtes de sécurité.

use super::error::ApiError;
use axum::extract::{Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use nixos_flakes_core::dashboard::{constant_time_eq, random_token, safe_next};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nom du cookie de session.
pub const COOKIE: &str = "nf_session";
/// Durée de validité d'un code d'ouverture à usage unique.
const CODE_TTL: Duration = Duration::from_secs(120);
/// Politique de sécurité du contenu, compatible avec une SPA Nuxt statique.
pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'";

/// Secrets et paramètres de sécurité d'une instance du serveur.
pub struct Security {
    pub port: u16,
    token: String,
    session: String,
    codes: Mutex<Vec<(String, Instant)>>,
}

impl std::fmt::Debug for Security {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Les secrets ne sont jamais affichés.
        f.debug_struct("Security")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// Mode d'authentification d'une requête `/api`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    /// `Authorization: Bearer <jeton>` (CLI).
    Bearer,
    /// Cookie de session (navigateur).
    Cookie,
}

impl AuthKind {
    /// Origine d'un job lancé avec cette authentification.
    pub fn origin(self) -> &'static str {
        match self {
            AuthKind::Bearer => "cli",
            AuthKind::Cookie => "dashboard",
        }
    }
}

impl Security {
    /// Nouveaux secrets aléatoires (jeton et secret de session distincts).
    pub fn new(port: u16) -> nixos_flakes_core::Result<Self> {
        Ok(Security::with_secrets(
            port,
            random_token()?,
            random_token()?,
        ))
    }

    pub fn with_secrets(port: u16, token: String, session: String) -> Self {
        Security {
            port,
            token,
            session,
            codes: Mutex::new(Vec::new()),
        }
    }

    /// Jeton principal (écrit dans `dashboard.json`).
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Code d'ouverture à usage unique (valide 2 min), accepté par `/auth?token=` comme le
    /// jeton : il évite de faire apparaître le jeton principal dans la ligne de commande du
    /// navigateur (visible par les autres utilisateurs via `/proc`).
    pub fn mint_code(&self) -> nixos_flakes_core::Result<String> {
        let code = random_token()?;
        let mut codes = super::super::app::lock(&self.codes);
        let now = Instant::now();
        codes.retain(|(_, t)| now.duration_since(*t) < CODE_TTL);
        codes.push((code.clone(), now));
        Ok(code)
    }

    /// Vrai si `candidate` est le jeton ou un code valide (le code est alors consommé).
    fn redeem(&self, candidate: &str) -> bool {
        if constant_time_eq(candidate, &self.token) {
            return true;
        }
        let mut codes = super::super::app::lock(&self.codes);
        let now = Instant::now();
        codes.retain(|(_, t)| now.duration_since(*t) < CODE_TTL);
        match codes
            .iter()
            .position(|(c, _)| constant_time_eq(candidate, c))
        {
            Some(i) => {
                codes.remove(i);
                true
            }
            None => false,
        }
    }

    fn hosts(&self) -> [String; 2] {
        [
            format!("127.0.0.1:{}", self.port),
            format!("localhost:{}", self.port),
        ]
    }

    fn origins(&self) -> [String; 2] {
        [
            format!("http://127.0.0.1:{}", self.port),
            format!("http://localhost:{}", self.port),
        ]
    }

    fn bearer_ok(&self, headers: &HeaderMap) -> bool {
        headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| constant_time_eq(t.trim(), &self.token))
    }

    fn cookie_ok(&self, headers: &HeaderMap) -> bool {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|kv| kv.trim().split_once('='))
            .any(|(k, v)| k == COOKIE && constant_time_eq(v, &self.session))
    }
}

fn header_str(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// En-têtes de sécurité ajoutés à toute réponse.
pub fn add_security_headers(resp: &mut Response) {
    let h = resp.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
}

/// Contrôle de chaque requête (voir `docs/ARCHITECTURE.md`, « Sécurité »).
pub async fn guard(State(sec): State<Arc<Security>>, mut req: Request, next: Next) -> Response {
    let mut resp = match check(&sec, &mut req) {
        Ok(()) => next.run(req).await,
        Err(e) => e.into_response(),
    };
    add_security_headers(&mut resp);
    resp
}

fn check(sec: &Security, req: &mut Request) -> Result<(), ApiError> {
    let headers = req.headers();
    // Rebinding DNS : seul l'hôte exact est servi.
    let host = header_str(headers, header::HOST).unwrap_or_default();
    if !sec.hosts().iter().any(|h| h == host) {
        return Err(ApiError::new(
            StatusCode::MISDIRECTED_REQUEST,
            format!("hôte refusé : « {host} »"),
            Some("ouvrez le tableau de bord par http://127.0.0.1:<port> (nixos-flakes open)."),
        ));
    }
    let path = req.uri().path();
    let is_api = path == "/api" || path.starts_with("/api/");
    let auth = if is_api {
        if sec.bearer_ok(headers) {
            Some(AuthKind::Bearer)
        } else if sec.cookie_ok(headers) {
            Some(AuthKind::Cookie)
        } else {
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "authentification requise",
                Some("ouvrez le tableau de bord avec « nixos-flakes open » (le lien change à chaque démarrage du démon)."),
            ));
        }
    } else {
        None
    };
    let mutating = matches!(
        *req.method(),
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    );
    if mutating {
        match header_str(headers, header::ORIGIN) {
            Some(o) if sec.origins().iter().any(|a| a == o) => {}
            Some(o) => {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    format!("origine refusée : « {o} »"),
                    None,
                ))
            }
            None if auth == Some(AuthKind::Bearer) => {}
            None => {
                return Err(ApiError::new(
                    StatusCode::FORBIDDEN,
                    "en-tête Origin manquant",
                    None,
                ))
            }
        }
        let json = header_str(headers, header::CONTENT_TYPE).is_some_and(|ct| {
            ct.split(';')
                .next()
                .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
        });
        if !json {
            return Err(ApiError::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "Content-Type: application/json obligatoire",
                None,
            ));
        }
    }
    if let Some(a) = auth {
        req.extensions_mut().insert(a);
    }
    Ok(())
}

/// Paramètres de `/auth`.
#[derive(Debug, serde::Deserialize)]
pub struct AuthQuery {
    token: Option<String>,
    next: Option<String>,
}

/// `GET /auth?token=…&next=…` : échange le jeton (ou un code) contre le cookie de session.
pub async fn auth(State(sec): State<Arc<Security>>, Query(q): Query<AuthQuery>) -> Response {
    let ok = q.token.as_deref().is_some_and(|t| sec.redeem(t));
    let mut resp = if ok {
        let location = safe_next(q.next.as_deref());
        let mut r = StatusCode::SEE_OTHER.into_response();
        let h = r.headers_mut();
        if let Ok(v) = HeaderValue::from_str(&location) {
            h.insert(header::LOCATION, v);
        }
        if let Ok(v) = HeaderValue::from_str(&format!(
            "{COOKIE}={}; HttpOnly; SameSite=Strict; Path=/",
            sec.session
        )) {
            h.insert(header::SET_COOKIE, v);
        }
        r
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Html(super::assets::page(
                "Lien expiré",
                "Ce lien d'ouverture n'est plus valable (le démon a redémarré ou le lien a déjà servi). Relancez « nixos-flakes open » ou utilisez l'entrée « Gestion des flakes » du menu des applications.",
            )),
        )
            .into_response()
    };
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}
