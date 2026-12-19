//! Serveur HTTP du tableau de bord : `127.0.0.1:<port>` seulement, sur le runtime tokio du
//! démon. API REST + SSE sous `/api`, échange du jeton contre un cookie sur `/auth`, fichiers
//! statiques de la SPA pour tout le reste. Contrat : `docs/ARCHITECTURE.md`.

pub mod api;
pub mod assets;
pub mod error;
pub mod security;
pub mod sse;

use super::app::{lock, App, DashboardState};
use assets::Assets;
use axum::extract::FromRef;
use axum::routing::{get, post, put};
use axum::Router;
use nixos_flakes_core::dashboard::{self, DashboardFile};
use security::Security;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Notify;

/// État du routeur.
#[derive(Clone)]
pub struct Http {
    pub app: Arc<App>,
    pub sec: Arc<Security>,
    pub assets: Arc<Assets>,
}

impl FromRef<Http> for Arc<App> {
    fn from_ref(h: &Http) -> Self {
        h.app.clone()
    }
}

impl FromRef<Http> for Arc<Security> {
    fn from_ref(h: &Http) -> Self {
        h.sec.clone()
    }
}

impl FromRef<Http> for Arc<Assets> {
    fn from_ref(h: &Http) -> Self {
        h.assets.clone()
    }
}

/// Routeur complet (protégé par `security::guard`).
pub fn router(http: Http) -> Router {
    Router::new()
        .route("/auth", get(security::auth))
        .route("/api/status", get(api::status))
        .route("/api/repos", get(api::repos))
        .route("/api/repos/{id}", get(api::repo))
        .route("/api/repos/{id}/role", post(api::set_role))
        .route("/api/scan", post(api::rescan))
        .route("/api/jobs", get(api::jobs).post(api::create_job))
        .route("/api/jobs/{id}", get(api::job))
        .route("/api/jobs/{id}/cancel", post(api::cancel_job))
        .route("/api/jobs/{id}/log", get(api::job_log))
        .route("/api/generations", get(api::generations))
        .route("/api/generations/diff", get(api::generations_diff))
        .route("/api/packages", get(api::packages))
        .route("/api/packages/search", get(api::package_search))
        .route("/api/packages/preview", post(api::package_preview))
        .route("/api/settings", get(api::settings).put(api::put_settings))
        .route(
            "/api/settings/github-token",
            put(api::put_token).delete(api::delete_token),
        )
        .route("/api/auto-upgrade", post(api::set_auto_upgrade))
        .route("/api/open-terminal", post(api::open_terminal))
        .route("/api/auth/code", post(api::auth_code))
        .route("/api/events", get(sse::events))
        .fallback(assets::serve)
        .layer(axum::middleware::from_fn_with_state(
            http.sec.clone(),
            security::guard,
        ))
        .with_state(http)
}

/// Serveur en cours d'exécution.
pub struct Server {
    file: Option<PathBuf>,
    shutdown: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    /// Arrêt propre : fin des connexions, suppression de `dashboard.json`.
    pub async fn stop(self) {
        self.shutdown.notify_one();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), self.task).await;
        if let Some(f) = &self.file {
            dashboard::remove_file(f, std::process::id());
        }
    }
}

fn set_state(app: &App, state: DashboardState) {
    *lock(&app.dashboard) = state;
}

/// Démarre le serveur ; en cas d'échec (port occupé…), l'état du tableau de bord porte
/// l'erreur et le démon continue sans HTTP.
pub async fn start(app: Arc<App>) -> Option<Server> {
    let port = app
        .config()
        .map(|c| c.dashboard_port_resolved().0)
        .unwrap_or(dashboard::DEFAULT_PORT);
    let fail = |error: String, piste: &str| {
        eprintln!("tableau de bord indisponible : {error}");
        set_state(
            &app,
            DashboardState {
                port,
                error: Some(error),
                piste: Some(piste.into()),
                ..DashboardState::default()
            },
        );
        None
    };
    let sec = match Security::new(port) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            return fail(
                format!("jeton impossible à générer : {e}"),
                "vérifiez /dev/urandom.",
            )
        }
    };
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            return fail(
                format!("le port {port} est déjà utilisé sur 127.0.0.1"),
                "choisissez un autre port (dashboard_port dans ~/.config/nixos-flakes/config.toml, ou services.nixos-flakes.dashboard.port) puis redémarrez le démon.",
            )
        }
        Err(e) => {
            return fail(
                format!("écoute impossible sur 127.0.0.1:{port} : {e}"),
                "vérifiez dashboard_port puis redémarrez le démon.",
            )
        }
    };
    let url = format!("http://127.0.0.1:{port}");
    let mut state = DashboardState {
        url: Some(url.clone()),
        port,
        security: Some(sec.clone()),
        ..DashboardState::default()
    };
    let file = dashboard::file_path();
    match &file {
        Some(path) => {
            let info = DashboardFile {
                url: url.clone(),
                token: sec.token().to_string(),
                pid: std::process::id(),
            };
            if let Err(e) = dashboard::write_file(path, &info) {
                state.error = Some(format!("{} non écrit : {e}", path.display()));
                state.piste = Some("la CLI ne pourra pas joindre le démon.".into());
            }
        }
        None => {
            state.error = Some("XDG_RUNTIME_DIR absent : dashboard.json non écrit".into());
            state.piste =
                Some("la CLI ne pourra pas joindre le démon (lancez-le dans une session).".into());
        }
    }
    set_state(&app, state);
    let shutdown = Arc::new(Notify::new());
    let stop = shutdown.clone();
    let http = Http {
        app: app.clone(),
        sec,
        assets: Arc::new(Assets::from_env()),
    };
    let task = tokio::spawn(async move {
        let r = axum::serve(listener, router(http))
            .with_graceful_shutdown(async move { stop.notified().await })
            .await;
        if let Err(e) = r {
            eprintln!("serveur du tableau de bord arrêté : {e}");
        }
    });
    eprintln!("tableau de bord : {url}");
    Some(Server {
        file,
        shutdown,
        task,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::jobs::tests::{test_app, wait_final};
    use axum::body::Body;
    use axum::http::{header, Method, Request, StatusCode};
    use axum::response::Response;
    use tower::ServiceExt;

    const PORT: u16 = 7399;
    const TOKEN: &str = "jeton-de-test";
    const SESSION: &str = "session-de-test";

    fn setup(assets: Option<PathBuf>) -> (Router, Arc<App>, tempfile::TempDir) {
        let (app, d) = test_app();
        let http = Http {
            app: app.clone(),
            sec: Arc::new(Security::with_secrets(PORT, TOKEN.into(), SESSION.into())),
            assets: Arc::new(Assets::new(assets)),
        };
        (router(http), app, d)
    }

    fn req(method: Method, uri: &str) -> axum::http::request::Builder {
        Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, format!("127.0.0.1:{PORT}"))
    }

    async fn send(r: &Router, req: Request<Body>) -> Response {
        r.clone().oneshot(req).await.unwrap()
    }

    async fn body(resp: Response) -> String {
        let b = axum::body::to_bytes(resp.into_body(), 1 << 20)
            .await
            .unwrap();
        String::from_utf8_lossy(&b).into_owned()
    }

    fn bearer(b: axum::http::request::Builder) -> axum::http::request::Builder {
        b.header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
    }

    fn cookie(b: axum::http::request::Builder) -> axum::http::request::Builder {
        b.header(header::COOKIE, format!("autre=1; nf_session={SESSION}"))
    }

    #[tokio::test]
    async fn host_header_is_checked_on_every_request() {
        let (r, _, _d) = setup(None);
        for host in ["evil.example:7399", "127.0.0.1:80", "127.0.0.1"] {
            let resp = send(
                &r,
                Request::builder()
                    .uri("/")
                    .header(header::HOST, host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::MISDIRECTED_REQUEST, "{host}");
            assert_eq!(resp.headers()["x-frame-options"], "DENY");
        }
        let resp = send(
            &r,
            Request::builder()
                .uri("/")
                .header(header::HOST, format!("localhost:{PORT}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn api_requires_bearer_or_cookie() {
        let (r, _, _d) = setup(None);
        let resp = send(
            &r,
            req(Method::GET, "/api/jobs").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let v: serde_json::Value = serde_json::from_str(&body(resp).await).unwrap();
        assert!(v["error"].as_str().unwrap().contains("authentification"));
        assert!(v["piste"].is_string());
        let bad = req(Method::GET, "/api/jobs")
            .header(header::AUTHORIZATION, "Bearer faux")
            .header(header::COOKIE, "nf_session=faux")
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(&r, bad).await.status(), StatusCode::UNAUTHORIZED);
        let ok = bearer(req(Method::GET, "/api/jobs"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(&r, ok).await.status(), StatusCode::OK);
        let ok = cookie(req(Method::GET, "/api/jobs"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(&r, ok).await.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn mutating_requests_check_origin_and_content_type() {
        let (r, _, _d) = setup(None);
        let job = r#"{"kind":"push"}"#;
        // Cookie sans Origin : refusé.
        let resp = send(
            &r,
            cookie(req(Method::POST, "/api/jobs"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(job))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        // Origine étrangère : refusée même avec le jeton.
        let resp = send(
            &r,
            bearer(req(Method::POST, "/api/jobs"))
                .header(header::ORIGIN, "http://evil.example")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(job))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        // Formulaire (Content-Type simple) : refusé.
        let resp = send(
            &r,
            cookie(req(Method::POST, "/api/jobs"))
                .header(header::ORIGIN, format!("http://127.0.0.1:{PORT}"))
                .header(header::CONTENT_TYPE, "text/plain")
                .body(Body::from(job))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        // Cookie + Origin exacte + JSON : accepté.
        let resp = send(
            &r,
            cookie(req(Method::POST, "/api/jobs"))
                .header(header::ORIGIN, format!("http://localhost:{PORT}"))
                .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
                .body(Body::from(job))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
        let v: serde_json::Value = serde_json::from_str(&body(resp).await).unwrap();
        assert_eq!(v["job"]["origin"], "dashboard");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn bearer_without_origin_creates_and_follows_a_job() {
        let (r, app, _d) = setup(None);
        let resp = send(
            &r,
            bearer(req(Method::POST, "/api/jobs"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"kind":"fetch"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::ACCEPTED);
        let v: serde_json::Value = serde_json::from_str(&body(resp).await).unwrap();
        let id = v["job"]["id"].as_str().unwrap().to_string();
        assert_eq!(v["job"]["origin"], "cli");
        wait_final(&app, &id).await;
        let resp = send(
            &r,
            bearer(req(Method::GET, &format!("/api/jobs/{id}?since=29")))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let v: serde_json::Value = serde_json::from_str(&body(resp).await).unwrap();
        assert_eq!(v["job"]["state"], "succeeded");
        assert_eq!(v["log"]["start"], 29);
        assert_eq!(v["log"]["next"], 30);
        assert_eq!(v["log"]["lines"][0], "ligne 29");
        let resp = send(
            &r,
            bearer(req(Method::GET, &format!("/api/jobs/{id}/log")))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert!(resp.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/plain"));
        assert_eq!(body(resp).await.lines().count(), 30);
        // Requête invalide : 400 au format d'erreur.
        let resp = send(
            &r,
            bearer(req(Method::POST, "/api/jobs"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"kind":"clean"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let v: serde_json::Value = serde_json::from_str(&body(resp).await).unwrap();
        assert!(v["error"].is_string());
        // Dépôt inconnu : 404.
        let resp = send(
            &r,
            bearer(req(Method::POST, "/api/jobs"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"kind":"fetch","repo":"0000000000000000"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn auto_upgrade_rejects_invalid_body() {
        // Corps invalide : refusé avant tout appel à systemctl (le vrai minuteur de la
        // session n'est jamais touché par les tests).
        let (r, _, _d) = setup(None);
        for bad in [r#"{"active":"oui"}"#, r#"{"active":true,"x":1}"#, "{}"] {
            let resp = send(
                &r,
                bearer(req(Method::POST, "/api/auto-upgrade"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(bad))
                    .unwrap(),
            )
            .await;
            assert!(resp.status().is_client_error(), "{bad}");
        }
    }

    async fn json_of(resp: Response) -> serde_json::Value {
        serde_json::from_str(&body(resp).await).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn settings_status_and_repos() {
        let (r, _, d) = setup(None);
        let get = |uri: &str| bearer(req(Method::GET, uri)).body(Body::empty()).unwrap();
        let put = |body: &str| {
            bearer(req(Method::PUT, "/api/settings"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let v = json_of(send(&r, get("/api/settings")).await).await;
        assert_eq!(v["scan_depth"], 4);
        assert!(v["github_token"]["present"].is_boolean());
        let resp = send(&r, put(r#"{"scan_depth":3,"dashboard_port":7400}"#)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let v = json_of(resp).await;
        assert_eq!(v["scan_depth"], 3);
        assert_eq!(v["dashboard_port"]["configured"], 7400);
        assert_eq!(v["dashboard_port"]["effective"], 7400);
        let saved = std::fs::read_to_string(d.path().join("config.toml")).unwrap();
        assert!(saved.contains("dashboard_port = 7400"), "{saved}");
        for bad in [
            r#"{"inconnu":1}"#,
            r#"{"scan_depth":0}"#,
            r#"{"dashboard_port":80}"#,
        ] {
            assert_eq!(
                send(&r, put(bad)).await.status(),
                StatusCode::BAD_REQUEST,
                "{bad}"
            );
        }

        let v = json_of(send(&r, get("/api/status")).await).await;
        assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(v["daemon"]["state"], "unknown");
        let id = v["system_repo"]["id"].as_str().unwrap().to_string();

        let v = json_of(send(&r, get("/api/repos")).await).await;
        let repos = v["repos"].as_array().unwrap();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0]["role"], "system");
        assert_eq!(repos[0]["id"], id.as_str());
        assert!(repos[0]["updates"].is_null());

        let v = json_of(send(&r, get(&format!("/api/repos/{id}"))).await).await;
        assert_eq!(v["repo"]["inputs"], serde_json::json!([]));
        assert!(v["repo"]["sync"].is_null());
        assert_eq!(
            send(&r, get("/api/repos/0000000000000000")).await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn security_headers_and_csp() {
        let (r, _, _d) = setup(None);
        let resp = send(&r, req(Method::GET, "/").body(Body::empty()).unwrap()).await;
        let h = resp.headers();
        assert_eq!(h["x-content-type-options"], "nosniff");
        assert_eq!(h["referrer-policy"], "no-referrer");
        assert_eq!(h["x-frame-options"], "DENY");
        assert_eq!(h["content-security-policy"], security::CSP);
        assert!(security::CSP.contains("frame-ancestors 'none'"));
        let resp = send(
            &r,
            bearer(req(Method::GET, "/api/nimporte"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
    }

    #[tokio::test]
    async fn auth_exchanges_token_for_cookie() {
        let (r, _, _d) = setup(None);
        let resp = send(
            &r,
            req(
                Method::GET,
                &format!("/auth?token={TOKEN}&next=%2Fjobs%2F12"),
            )
            .body(Body::empty())
            .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SEE_OTHER);
        assert_eq!(resp.headers()[header::LOCATION], "/jobs/12");
        let c = resp.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(c.starts_with(&format!("nf_session={SESSION};")));
        for attr in ["HttpOnly", "SameSite=Strict", "Path=/"] {
            assert!(c.contains(attr), "{c}");
        }
        assert!(!c.contains(TOKEN), "le cookie n'est pas le jeton");
        // Redirection vers une autre origine refusée.
        let resp = send(
            &r,
            req(
                Method::GET,
                &format!("/auth?token={TOKEN}&next=//evil.example"),
            )
            .body(Body::empty())
            .unwrap(),
        )
        .await;
        assert_eq!(resp.headers()[header::LOCATION], "/");
        // Mauvais jeton.
        let resp = send(
            &r,
            req(Method::GET, "/auth?token=faux")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert!(resp.headers().get(header::SET_COOKIE).is_none());
    }

    #[tokio::test]
    async fn one_time_codes_work_once() {
        let (r, _, _d) = setup(None);
        let resp = send(
            &r,
            bearer(req(Method::POST, "/api/auth/code"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let v: serde_json::Value = serde_json::from_str(&body(resp).await).unwrap();
        let code = v["code"].as_str().unwrap().to_string();
        let use_code = || {
            req(Method::GET, &format!("/auth?token={code}"))
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(send(&r, use_code()).await.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            send(&r, use_code()).await.status(),
            StatusCode::UNAUTHORIZED
        );
    }

    #[tokio::test]
    async fn spa_files_fallback_and_placeholder() {
        // Sans SPA : page d'attente.
        let (r, _, _d) = setup(None);
        let resp = send(&r, req(Method::GET, "/repos").body(Body::empty()).unwrap()).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(body(resp).await.contains("Tableau de bord non installé"));

        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("_nuxt")).unwrap();
        std::fs::write(dir.path().join("index.html"), "<html>INDEX</html>").unwrap();
        std::fs::write(dir.path().join("_nuxt/app.abc123.js"), "console.log(1)").unwrap();
        std::fs::write(dir.path().join("favicon.svg"), "<svg/>").unwrap();
        let (r, _, _d2) = setup(Some(dir.path().to_path_buf()));

        let resp = send(&r, req(Method::GET, "/").body(Body::empty()).unwrap()).await;
        assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(
            resp.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        assert_eq!(body(resp).await, "<html>INDEX</html>");

        let resp = send(
            &r,
            req(Method::GET, "/_nuxt/app.abc123.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(
            resp.headers()[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        assert!(resp.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable"));

        let resp = send(
            &r,
            req(Method::GET, "/favicon.svg")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "image/svg+xml");

        // Route inconnue de la SPA : index.html.
        let resp = send(
            &r,
            req(Method::GET, "/jobs/12345").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body(resp).await, "<html>INDEX</html>");
        // Fichier à empreinte absent : 404, pas de repli.
        let resp = send(
            &r,
            req(Method::GET, "/_nuxt/absent.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        // Traversée : refusée.
        let resp = send(
            &r,
            req(Method::GET, "/%2e%2e/%2e%2e/etc/passwd")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sse_emits_status_then_job_changes() {
        use futures_util::StreamExt;
        let (r, app, _d) = setup(None);
        let resp = send(
            &r,
            cookie(req(Method::GET, "/api/events"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(resp.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream"));
        let mut stream = resp.into_body().into_data_stream();
        let mut text = String::new();
        let first = stream.next().await.unwrap().unwrap();
        text.push_str(&String::from_utf8_lossy(&first));
        assert!(text.contains("event: status"), "{text}");
        let job = app
            .submit(
                nixos_flakes_core::jobs::JobSpec::Fetch { repo: None },
                "cli",
            )
            .unwrap();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while !text.contains("\"state\":\"succeeded\"") || !text.contains("event: log") {
            let chunk = tokio::time::timeout_at(deadline, stream.next())
                .await
                .expect("événements SSE attendus")
                .unwrap()
                .unwrap();
            text.push_str(&String::from_utf8_lossy(&chunk));
            app.flush_jobs();
        }
        assert!(text.contains("event: job"));
        assert!(text.contains(&job.id));
        assert!(text.contains("\nid: "), "événements numérotés");
    }
}
