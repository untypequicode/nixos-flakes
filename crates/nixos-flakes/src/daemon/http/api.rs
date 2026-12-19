//! Points d'entrée REST de `/api` (contrat complet : `docs/ARCHITECTURE.md`). Les handlers
//! restent minces : la logique est dans la bibliothèque, appelée sur un thread bloquant.

use super::error::ApiError;
use super::security::AuthKind;
use crate::daemon::app::{canon, lock, repo_name, App};
use crate::daemon::events::Event;
use crate::daemon::runner;
use crate::report::{role_key, source_key, ChangeJson, GitJson};
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use nixos_flakes_core::config::{self, Config, Role};
use nixos_flakes_core::jobs::JobSpec;
use nixos_flakes_core::{git, nix, scan, token};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

type ApiResult = Result<Response, ApiError>;

/// Exécute `f` sur un thread bloquant.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(format!("tâche interrompue : {e}")))
}

fn config_of(app: &App) -> Result<Config, ApiError> {
    app.config().map_err(|e| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("configuration illisible : {e}"),
            Some("corrigez ~/.config/nixos-flakes/config.toml."),
        )
    })
}

// ---------------------------------------------------------------------------
// Statut
// ---------------------------------------------------------------------------

/// `GET /api/status`.
pub async fn status(State(app): State<Arc<App>>) -> ApiResult {
    let config = app.config();
    let system = config.as_ref().ok().and_then(Config::system_repo_resolved);
    let target = blocking(nixos_flakes_core::helper::system_target).await?;
    let dash = lock(&app.dashboard).clone();
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "daemon": app.status(),
        "config_path": app.config_path.display().to_string(),
        "config_error": config.as_ref().err(),
        "system_repo": system.map(|s| json!({
            "id": nixos_flakes_core::status::repo_id(&s.path),
            "path": s.path.display().to_string(),
            "source": source_key(s.source),
            "attr": s.attr,
        })),
        "helper_target": target.as_ref().ok().map(|t| json!({
            "repo": t.repo.display().to_string(),
            "attr": t.attr,
        })),
        "helper_target_error": target.as_ref().err(),
        "dashboard": {
            "url": dash.url,
            "port": dash.port,
            "error": dash.error,
            "piste": dash.piste,
        },
        "jobs": app.jobs.active(),
        "auto_upgrade": lock(&app.timer).clone(),
    }))
    .into_response())
}

// ---------------------------------------------------------------------------
// Dépôts
// ---------------------------------------------------------------------------

/// Dépôts connus : système, suivis, détectés (scan, en cache), ignorés ; sans doublon.
async fn known_repos(app: &Arc<App>, rescan: bool) -> Result<Vec<(PathBuf, Role)>, ApiError> {
    let config = config_of(app)?;
    let scanned = lock(&app.cache).scanned.clone();
    let scanned = match scanned {
        Some(s) if !rescan => s,
        _ => {
            let (roots, depth) = (config.scan_roots.clone(), config.scan_depth);
            let found = blocking(move || scan::scan(&roots, depth)).await?;
            lock(&app.cache).scanned = Some(found.clone());
            found
        }
    };
    blocking(move || {
        let mut out: Vec<(PathBuf, Role)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut push = |p: PathBuf, out: &mut Vec<(PathBuf, Role)>| {
            if seen.insert(canon(&p)) {
                let role = config.role(&p);
                out.push((p, role));
            }
        };
        if let Some(s) = config.system_repo_resolved() {
            push(s.path, &mut out);
        }
        for p in config.tracked.iter().chain(&scanned).chain(&config.ignored) {
            push(p.clone(), &mut out);
        }
        out
    })
    .await
}

async fn find_repo(app: &Arc<App>, id: &str) -> Result<(PathBuf, Role), ApiError> {
    known_repos(app, false)
        .await?
        .into_iter()
        .find(|(p, _)| nixos_flakes_core::status::repo_id(p) == id)
        .ok_or_else(|| ApiError::not_found(format!("dépôt inconnu : {id}")))
}

/// Vue d'un dépôt (sans les détails).
fn repo_view(app: &App, path: &Path, role: Role, git: &git::GitState) -> Value {
    let entry = app.repo_entry(path);
    let id = nixos_flakes_core::status::repo_id(path);
    let job = app
        .jobs
        .active()
        .into_iter()
        .find(|j| j.repo_id.as_deref() == Some(id.as_str()))
        .map(|j| j.id);
    json!({
        "id": id,
        "path": path.display().to_string(),
        "name": repo_name(path),
        "role": role_key(role),
        "git": GitJson::from(git),
        "updates": entry.pending.as_ref().map(|p| p.iter().map(ChangeJson::from).collect::<Vec<_>>()),
        "checked_at": entry.checked_at,
        "error": entry.error,
        "job": job,
    })
}

async fn repos_json(app: &Arc<App>, rescan: bool) -> ApiResult {
    let repos = known_repos(app, rescan).await?;
    let states = blocking(move || {
        repos
            .into_iter()
            .map(|(p, r)| {
                let g = git::state(&p).unwrap_or_default();
                (p, r, g)
            })
            .collect::<Vec<_>>()
    })
    .await?;
    let list: Vec<Value> = states
        .iter()
        .map(|(p, r, g)| repo_view(app, p, *r, g))
        .collect();
    Ok(Json(json!({ "repos": list })).into_response())
}

/// `GET /api/repos`.
pub async fn repos(State(app): State<Arc<App>>) -> ApiResult {
    repos_json(&app, false).await
}

/// `POST /api/scan`.
pub async fn rescan(State(app): State<Arc<App>>) -> ApiResult {
    let r = repos_json(&app, true).await;
    app.bus.emit(Event::Repos(Vec::new()));
    r
}

/// `GET /api/repos/{id}`.
pub async fn repo(State(app): State<Arc<App>>, UrlPath(id): UrlPath<String>) -> ApiResult {
    let (path, role) = find_repo(&app, &id).await?;
    let p = path.clone();
    let (git, inputs, sync) = blocking(move || {
        let g = git::state(&p).unwrap_or_default();
        let inputs = nix::list_inputs(&p);
        let sync = g.is_repo.then(|| git::sync_status(&p));
        (g, inputs, sync)
    })
    .await?;
    let mut v = repo_view(&app, &path, role, &git);
    let obj = v.as_object_mut().ok_or_else(|| ApiError::internal("vue"))?;
    match inputs {
        Ok(list) => {
            obj.insert(
                "inputs".into(),
                Value::Array(
                    list.into_iter()
                        .map(|i| {
                            json!({
                                "name": i.name,
                                "rev": i.rev,
                                "short_rev": i.short_rev,
                                "last_modified": i.last_modified,
                                "kind": i.kind,
                                "url": i.url,
                                "follows": i.node.is_none(),
                            })
                        })
                        .collect(),
                ),
            );
            obj.insert("inputs_error".into(), Value::Null);
        }
        Err(e) => {
            obj.insert("inputs".into(), json!([]));
            obj.insert("inputs_error".into(), json!(e.to_string()));
        }
    }
    match sync {
        Some(Ok(s)) => {
            obj.insert("sync".into(), runner::sync_json(&s));
            obj.insert("sync_error".into(), Value::Null);
        }
        Some(Err(e)) => {
            obj.insert("sync".into(), Value::Null);
            obj.insert("sync_error".into(), json!(e.to_string()));
        }
        None => {
            obj.insert("sync".into(), Value::Null);
            obj.insert("sync_error".into(), Value::Null);
        }
    }
    Ok(Json(json!({ "repo": v })).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleBody {
    role: String,
    #[serde(default)]
    attr: Option<String>,
}

/// `POST /api/repos/{id}/role`.
pub async fn set_role(
    State(app): State<Arc<App>>,
    UrlPath(id): UrlPath<String>,
    Json(body): Json<RoleBody>,
) -> ApiResult {
    let role = runner::parse_role(&body.role).ok_or_else(|| {
        ApiError::bad_request(
            format!("rôle inconnu : « {} »", body.role),
            Some("valeurs : system, tracked, detected, ignored"),
        )
    })?;
    let (path, _) = find_repo(&app, &id).await?;
    let mut config = config_of(&app)?;
    let cfg_path = app.config_path.clone();
    let p = path.clone();
    blocking(move || -> Result<(), ApiError> {
        if role == Role::System {
            if !p.join("flake.nix").is_file() {
                return Err(ApiError::bad_request(
                    format!("pas de flake.nix dans {}", p.display()),
                    None,
                ));
            }
            config::validate_repo_path(&p)?;
            if let Some(a) = &body.attr {
                config::validate_attr(a)?;
            }
            config.system_attr = body.attr.clone();
        }
        config.set_role(&p, role);
        config.save(&cfg_path)?;
        Ok(())
    })
    .await??;
    app.bus.emit(Event::Repos(Vec::new()));
    app.recompute_status();
    let git = blocking(move || git::state(&path).unwrap_or_default()).await?;
    let (path, role) = find_repo(&app, &id).await?;
    Ok(Json(json!({ "repo": repo_view(&app, &path, role, &git) })).into_response())
}

// ---------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------

/// Requête de job : `repo` (identifiant) remplacé par le chemin, puis analyse de `JobSpec`.
async fn parse_job(app: &Arc<App>, mut body: Value) -> Result<JobSpec, ApiError> {
    let obj = body
        .as_object_mut()
        .ok_or_else(|| ApiError::bad_request("objet JSON attendu", None))?;
    if let Some(r) = obj.get("repo").cloned() {
        match r {
            Value::Null => {
                obj.remove("repo");
            }
            Value::String(id) => {
                let (path, _) = find_repo(app, &id).await?;
                obj.insert("repo".into(), json!(path.display().to_string()));
            }
            _ => return Err(ApiError::bad_request("repo : identifiant attendu", None)),
        }
    }
    serde_json::from_value::<JobSpec>(body)
        .map_err(|e| ApiError::bad_request(format!("requête de job invalide : {e}"), None))
}

/// `POST /api/jobs`.
pub async fn create_job(
    State(app): State<Arc<App>>,
    Extension(auth): Extension<AuthKind>,
    Json(body): Json<Value>,
) -> ApiResult {
    let spec = parse_job(&app, body).await?;
    let job = app.submit(spec, auth.origin())?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "job": job }))).into_response())
}

/// `GET /api/jobs`.
pub async fn jobs(State(app): State<Arc<App>>) -> ApiResult {
    Ok(Json(json!({ "jobs": app.jobs.list() })).into_response())
}

#[derive(Debug, Deserialize)]
pub struct SinceQuery {
    since: Option<u64>,
}

/// `GET /api/jobs/{id}?since=N`.
pub async fn job(
    State(app): State<Arc<App>>,
    UrlPath(id): UrlPath<String>,
    Query(q): Query<SinceQuery>,
) -> ApiResult {
    let entry = app
        .jobs
        .get(&id)
        .ok_or_else(|| ApiError::not_found(format!("job inconnu : {id}")))?;
    let (start, next, lines) = entry.log_since(q.since.unwrap_or(0));
    Ok(Json(json!({
        "job": entry.snapshot(),
        "log": { "start": start, "next": next, "lines": lines },
    }))
    .into_response())
}

/// `POST /api/jobs/{id}/cancel`.
pub async fn cancel_job(State(app): State<Arc<App>>, UrlPath(id): UrlPath<String>) -> ApiResult {
    let job = app.cancel_job(&id)?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "job": job }))).into_response())
}

/// `GET /api/jobs/{id}/log` : journal complet (texte).
pub async fn job_log(State(app): State<Arc<App>>, UrlPath(id): UrlPath<String>) -> ApiResult {
    let from_disk = app.log_store.as_ref().and_then(|s| s.read(&id));
    let text = match (from_disk, app.jobs.get(&id)) {
        (Some(t), _) => t,
        (None, Some(e)) => {
            let (_, _, lines) = e.log_since(0);
            lines.join("\n") + "\n"
        }
        (None, None) => return Err(ApiError::not_found(format!("job inconnu : {id}"))),
    };
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}

// ---------------------------------------------------------------------------
// Générations
// ---------------------------------------------------------------------------

/// `GET /api/generations` (de la plus récente à la plus ancienne).
pub async fn generations() -> ApiResult {
    let mut gens = blocking(nixos_flakes_core::generations::list).await??;
    gens.reverse();
    Ok(Json(json!({ "generations": gens })).into_response())
}

#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    from: u32,
    to: u32,
}

/// `GET /api/generations/diff?from=N&to=M`.
pub async fn generations_diff(Query(q): Query<DiffQuery>) -> ApiResult {
    let (from, to) = (q.from, q.to);
    let changes =
        blocking(move || nixos_flakes_core::closure_diff::diff_generations(from, to)).await??;
    Ok(Json(json!({ "from": from, "to": to, "changes": changes })).into_response())
}

// ---------------------------------------------------------------------------
// Paquets
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct RepoQuery {
    repo: Option<String>,
}

async fn repo_or_system(app: &Arc<App>, id: Option<&str>) -> Result<PathBuf, ApiError> {
    match id {
        Some(id) => Ok(find_repo(app, id).await?.0),
        None => config_of(app)?
            .system_repo_resolved()
            .map(|s| s.path)
            .ok_or_else(|| {
                ApiError::bad_request("aucun dépôt système défini", Some(config::SYSTEM_REPO_HINT))
            }),
    }
}

/// `GET /api/packages?repo=ID`.
pub async fn packages(State(app): State<Arc<App>>, Query(q): Query<RepoQuery>) -> ApiResult {
    let repo = repo_or_system(&app, q.repo.as_deref()).await?;
    let r = repo.clone();
    let files = blocking(move || crate::pkg::list_structured(&r)).await?;
    Ok(Json(json!({
        "repo": nixos_flakes_core::status::repo_id(&repo),
        "path": repo.display().to_string(),
        "files": files,
    }))
    .into_response())
}

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    q: String,
    limit: Option<usize>,
}

/// `GET /api/packages/search?q=…&limit=N`.
pub async fn package_search(Query(q): Query<SearchQuery>) -> ApiResult {
    if q.q.trim().is_empty() {
        return Err(ApiError::bad_request("q est vide", None));
    }
    let limit = q.limit.unwrap_or(20).clamp(1, 100);
    let hits = blocking(move || nixos_flakes_core::nixconf::search(q.q.trim(), limit))
        .await?
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.to_string(), None))?;
    let results: Vec<Value> = hits
        .into_iter()
        .map(|h| {
            json!({
                "attr": h.attr,
                "name": h.name,
                "version": h.version,
                "description": h.description,
                "license": h.license,
                "from_cache": h.from_cache,
            })
        })
        .collect();
    Ok(Json(json!({ "results": results })).into_response())
}

/// `POST /api/packages/preview` : même corps qu'un job `pkg_*`, rien n'est écrit.
pub async fn package_preview(State(app): State<Arc<App>>, Json(body): Json<Value>) -> ApiResult {
    let spec = parse_job(&app, body).await?;
    if !matches!(
        spec,
        JobSpec::PkgAdd { .. } | JobSpec::PkgRemove { .. } | JobSpec::PkgMove { .. }
    ) {
        return Err(ApiError::bad_request(
            "kind doit être pkg_add, pkg_remove ou pkg_move",
            None,
        ));
    }
    spec.validate()
        .map_err(|e| ApiError::bad_request(e, None))?;
    let repo = repo_or_system(&app, None)
        .await
        .map(|sys| spec.repo().map_or(sys, Path::to_path_buf))?;
    let v = blocking(move || runner::pkg_preview(&spec, &repo))
        .await?
        .map_err(|e| ApiError::bad_request(e, None))?;
    Ok(Json(v).into_response())
}

// ---------------------------------------------------------------------------
// Réglages
// ---------------------------------------------------------------------------

fn token_json() -> Value {
    let (source, path, readable) = match token::source() {
        token::Source::Fichier(p) => ("file", Some(p), None),
        token::Source::Interface => ("dashboard", token::path().ok(), None),
        token::Source::Systeme { path, lisible } => ("system", Some(path), Some(lisible)),
        token::Source::Aucun => ("none", None, None),
    };
    json!({
        "present": token::exists(),
        "source": source,
        "path": path.map(|p| p.display().to_string()),
        "readable": readable,
        "editable": source != "file",
    })
}

fn settings_json(app: &App, config: &Config) -> Value {
    let listening = {
        let d = lock(&app.dashboard);
        d.url.is_some().then_some(d.port)
    };
    let (effective, source) = config.dashboard_port_resolved();
    json!({
        "config_path": app.config_path.display().to_string(),
        "scan_roots": config.scan_roots.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        "scan_depth": config.scan_depth,
        "check_interval_minutes": config.check_interval_minutes,
        "dashboard_port": {
            "configured": config.dashboard_port,
            "system_default": config::system_dashboard_port(),
            "effective": effective,
            "source": source,
            "listening": listening,
            "restart_needed": listening.is_some_and(|l| l != effective),
        },
        "browser_command": config.browser_command,
        "github_token": token_json(),
    })
}

/// `GET /api/settings`.
pub async fn settings(State(app): State<Arc<App>>) -> ApiResult {
    let config = config_of(&app)?;
    let a = app.clone();
    let v = blocking(move || settings_json(&a, &config)).await?;
    Ok(Json(v).into_response())
}

/// Applique un réglage modifié ; erreur 400 explicite.
fn apply_setting(config: &mut Config, key: &str, v: &Value) -> Result<(), ApiError> {
    let bad = |m: &str| ApiError::bad_request(format!("{key} : {m}"), None);
    match key {
        "scan_roots" => {
            let arr = v.as_array().ok_or_else(|| bad("liste de chemins attendue"))?;
            let mut roots = Vec::new();
            for r in arr {
                let s = r.as_str().ok_or_else(|| bad("chemin attendu"))?;
                let p = if let Some(rest) = s.strip_prefix("~/") {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest)
                } else {
                    PathBuf::from(s)
                };
                if !p.is_absolute() {
                    return Err(bad(&format!("chemin absolu attendu : « {s} »")));
                }
                roots.push(p);
            }
            config.scan_roots = roots;
        }
        "scan_depth" => {
            let n = v
                .as_u64()
                .filter(|n| (1..=10).contains(n))
                .ok_or_else(|| bad("entier de 1 à 10 attendu"))?;
            config.scan_depth = u8::try_from(n).unwrap_or(4);
        }
        "check_interval_minutes" => {
            let n = v
                .as_u64()
                .filter(|n| *n <= 7 * 24 * 60)
                .ok_or_else(|| bad("minutes (0 = jamais, au plus 10080) attendues"))?;
            config.check_interval_minutes = u32::try_from(n).unwrap_or(60);
        }
        "dashboard_port" => {
            config.dashboard_port = match v {
                Value::Null => None,
                _ => Some(
                    v.as_u64()
                        .filter(|n| (1024..=65535).contains(n))
                        .and_then(|n| u16::try_from(n).ok())
                        .ok_or_else(|| bad("port de 1024 à 65535, ou null"))?,
                ),
            };
        }
        "browser_command" => {
            config.browser_command = match v {
                Value::Null => None,
                Value::String(s) if s.trim().is_empty() => None,
                Value::String(s) => {
                    let words = shell_words::split(s)
                        .map_err(|e| bad(&format!("découpage impossible : {e}")))?;
                    if words.is_empty() {
                        None
                    } else {
                        Some(s.clone())
                    }
                }
                _ => return Err(bad("texte ou null attendu")),
            };
        }
        _ => {
            return Err(ApiError::bad_request(
                format!("réglage inconnu : {key}"),
                Some("réglages modifiables : scan_roots, scan_depth, check_interval_minutes, dashboard_port, browser_command"),
            ))
        }
    }
    Ok(())
}

/// `PUT /api/settings` (champs partiels).
pub async fn put_settings(
    State(app): State<Arc<App>>,
    Json(body): Json<Map<String, Value>>,
) -> ApiResult {
    let mut config = config_of(&app)?;
    for (k, v) in &body {
        apply_setting(&mut config, k, v)?;
    }
    let path = app.config_path.clone();
    let c = config.clone();
    blocking(move || c.save(&path)).await??;
    lock(&app.cache).scanned = None;
    app.bus.emit(Event::Repos(Vec::new()));
    let a = app.clone();
    let v = blocking(move || settings_json(&a, &config)).await?;
    Ok(Json(v).into_response())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenBody {
    token: String,
}

/// `PUT /api/settings/github-token`.
pub async fn put_token(Json(body): Json<TokenBody>) -> ApiResult {
    if matches!(token::source(), token::Source::Fichier(_)) {
        return Err(ApiError::conflict(
            "le jeton GitHub est fourni par la configuration NixOS (githubTokenFile)",
            Some("modifiez le fichier désigné par services.nixos-flakes.githubTokenFile."),
        ));
    }
    blocking(move || token::save(&body.token)).await??;
    Ok(Json(json!({ "github_token": blocking(token_json).await? })).into_response())
}

/// `DELETE /api/settings/github-token`.
pub async fn delete_token() -> ApiResult {
    blocking(token::clear).await??;
    Ok(Json(json!({ "github_token": blocking(token_json).await? })).into_response())
}

// ---------------------------------------------------------------------------
// Divers
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoUpgradeBody {
    active: bool,
}

/// `POST /api/auto-upgrade` : suspend ou reprend le minuteur jusqu'à la prochaine session.
pub async fn set_auto_upgrade(
    State(app): State<Arc<App>>,
    Json(body): Json<AutoUpgradeBody>,
) -> ApiResult {
    let a = app.clone();
    blocking(move || crate::daemon::refresh_timer(&a)).await?;
    if !lock(&app.timer).installed {
        return Err(ApiError::conflict(
            "le minuteur de la mise à niveau automatique n'est pas installé",
            Some("définissez services.nixos-flakes.interval dans la configuration NixOS."),
        ));
    }
    let a = app.clone();
    blocking(move || crate::daemon::set_timer_active(&a, body.active))
        .await?
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "auto_upgrade": lock(&app.timer).clone() })).into_response())
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerminalBody {
    #[serde(default)]
    repo: Option<String>,
}

/// `POST /api/open-terminal`.
pub async fn open_terminal(
    State(app): State<Arc<App>>,
    Json(body): Json<TerminalBody>,
) -> ApiResult {
    let dir = repo_or_system(&app, body.repo.as_deref()).await?;
    let program = blocking(move || crate::open::launch_terminal(&dir))
        .await?
        .map_err(|e| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                e,
                Some("installez xdg-terminal-exec ou définissez $TERMINAL."),
            )
        })?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "terminal": program }))).into_response())
}

/// `POST /api/auth/code` (CLI) : code d'ouverture à usage unique pour `/auth?token=`.
pub async fn auth_code(
    State(sec): State<Arc<super::security::Security>>,
    Extension(auth): Extension<AuthKind>,
) -> ApiResult {
    if auth != AuthKind::Bearer {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "réservé à la CLI (jeton)",
            None,
        ));
    }
    let code = sec.mint_code()?;
    Ok(Json(json!({ "code": code })).into_response())
}
