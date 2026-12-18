//! Icône d'état (StatusNotifierItem) hébergée par le démon, via `ksni`, avec le menu complet.
//! Les actions lancent des jobs par le même chemin que l'API (`App::submit`).

use super::app::{lock, repo_name, App, TimerInfo};
use nixos_flakes_core::daemon::{now_unix, DaemonStatus, StateKind};
use nixos_flakes_core::generations::Generation;
use nixos_flakes_core::helper::Mode;
use nixos_flakes_core::icon::flake_argb;
use nixos_flakes_core::jobs::{JobSnapshot, JobSpec, JobState};
use std::sync::Arc;

/// Tailles des pixmaps proposées à l'hôte de la zone de notification.
const SIZES: [i32; 6] = [16, 22, 24, 32, 48, 64];
/// Générations affichées dans le sous-menu.
const GENERATIONS_SHOWN: usize = 5;
/// Unité systemd du minuteur de la mise à niveau automatique.
pub const TIMER_UNIT: &str = "nixos-flakes-upgrade.timer";

/// Couleur (RGB) du flocon selon l'état.
pub fn color(kind: StateKind) -> [u8; 3] {
    match kind {
        StateKind::Unknown | StateKind::UpToDate => [0x2e, 0xa0, 0x43],
        StateKind::Updates => [0xe0, 0x8a, 0x1e],
        StateKind::Error => [0xd1, 0x34, 0x38],
    }
}

/// Phrase d'état (infobulle).
pub fn describe(status: &DaemonStatus) -> String {
    if status.checking {
        return "Vérification en cours…".into();
    }
    match status.state {
        StateKind::Unknown => "Pas encore vérifié".into(),
        StateKind::UpToDate => "Tout est à jour".into(),
        StateKind::Updates if status.updates == 1 => "1 mise à jour disponible".into(),
        StateKind::Updates => format!("{} mises à jour disponibles", status.updates),
        StateKind::Error => status
            .message
            .as_deref()
            .and_then(|m| m.lines().next())
            .map_or_else(|| "Erreur".into(), |l| format!("Erreur : {l}")),
    }
}

/// Ligne d'état du menu : job en cours, sinon « 3 mises à jour · vérifié il y a 12 min ».
pub fn status_line(m: &TrayModel, now: i64) -> String {
    if let Some(j) = m.jobs.iter().find(|j| j.state == JobState::Running) {
        return match j.progress.percent {
            Some(p) => format!("{} · {p} %", j.label),
            None => format!("{}…", j.label),
        };
    }
    let base = describe(&m.status);
    match (m.status.state, m.status.checked_at) {
        (StateKind::UpToDate | StateKind::Updates, Some(t)) if !m.status.checking => {
            format!("{base} · vérifié {}", crate::commands::ago(now, t))
        }
        _ => base,
    }
}

fn pixmaps(kind: StateKind) -> Vec<ksni::Icon> {
    SIZES
        .into_iter()
        .map(|size| ksni::Icon {
            width: size,
            height: size,
            data: flake_argb(color(kind), usize::try_from(size).unwrap_or(1)),
        })
        .collect()
}

/// Données affichées par l'icône (copie, construite par le démon).
#[derive(Debug, Clone, Default)]
pub struct TrayModel {
    pub status: DaemonStatus,
    /// (dépôt, input) en attente, dépôts surveillés seulement.
    pub pending: Vec<(String, String)>,
    /// Jobs actifs.
    pub jobs: Vec<JobSnapshot>,
    pub generations: Vec<Generation>,
    pub timer: TimerInfo,
    /// Identifiant du dépôt système.
    pub system_id: Option<String>,
}

impl TrayModel {
    /// Construit le modèle à partir de l'état du démon.
    pub fn from_app(app: &App) -> Self {
        let config = app.config().ok();
        let system = config
            .as_ref()
            .and_then(nixos_flakes_core::config::Config::system_repo_resolved);
        let mut pending = Vec::new();
        if let Some(c) = &config {
            for repo in App::monitored(c) {
                let e = app.repo_entry(&repo);
                for ch in e.pending.unwrap_or_default() {
                    pending.push((repo_name(&repo), ch.name));
                }
            }
        }
        let mut generations = lock(&app.generations).clone();
        generations.sort_by_key(|g| std::cmp::Reverse(g.number));
        generations.truncate(GENERATIONS_SHOWN);
        TrayModel {
            status: app.status(),
            pending,
            jobs: app.jobs.active(),
            generations,
            timer: lock(&app.timer).clone(),
            system_id: system.map(|s| nixos_flakes_core::status::repo_id(&s.path)),
        }
    }

    /// Un job actif touche le dépôt système (ou une opération privilégiée est en cours).
    pub fn system_busy(&self) -> bool {
        self.jobs
            .iter()
            .any(|j| j.spec.is_privileged() || (j.repo_id.is_some() && j.repo_id == self.system_id))
    }

    /// Une opération privilégiée est active.
    pub fn privileged_busy(&self) -> bool {
        self.jobs.iter().any(|j| j.spec.is_privileged())
    }

    /// Une vérification complète est active.
    pub fn checking(&self) -> bool {
        self.status.checking
            || self
                .jobs
                .iter()
                .any(|j| matches!(j.spec, JobSpec::Check { repo: None }))
    }
}

/// Icône d'état : pas de « Quitter », le démon vit avec la session.
pub struct StatusTray {
    pub model: TrayModel,
    pub app: Arc<App>,
    pub rt: tokio::runtime::Handle,
}

impl StatusTray {
    fn submit(&self, spec: JobSpec) {
        let app = self.app.clone();
        self.rt.spawn(async move {
            if let Err(e) = app.submit(spec, "tray") {
                eprintln!("icône d'état : {}", e.error);
                let body = e.error.clone();
                tokio::task::spawn_blocking(move || {
                    nixos_flakes_core::notify::desktop("Action impossible", &body, false);
                });
            }
        });
    }

    fn open(&self, page: &str) {
        let app = self.app.clone();
        let page = page.to_string();
        self.rt.spawn_blocking(move || {
            if let Err(e) = super::open_page(&app, &page) {
                eprintln!("ouverture du tableau de bord : {e}");
                nixos_flakes_core::notify::desktop("Tableau de bord indisponible", &e, false);
            }
        });
    }

    fn terminal(&self) {
        let app = self.app.clone();
        self.rt.spawn_blocking(move || {
            let dir = app
                .config()
                .ok()
                .and_then(|c| c.system_repo_resolved())
                .map(|s| s.path);
            let res = match dir {
                Some(d) => crate::open::launch_terminal(&d).map(|_| ()),
                None => Err("aucun dépôt système défini".to_string()),
            };
            if let Err(e) = res {
                nixos_flakes_core::notify::desktop("Terminal indisponible", &e, false);
            }
        });
    }

    fn toggle_timer(&self, start: bool) {
        let app = self.app.clone();
        self.rt.spawn_blocking(move || {
            let verb = if start { "start" } else { "stop" };
            let _ = std::process::Command::new("systemctl")
                .args(["--user", verb, TIMER_UNIT])
                .stdin(std::process::Stdio::null())
                .status();
            super::refresh_timer(&app);
        });
    }
}

fn item(
    label: impl Into<String>,
    enabled: bool,
    f: impl Fn(&mut StatusTray) + Send + Sync + 'static,
) -> ksni::MenuItem<StatusTray> {
    ksni::menu::StandardItem {
        label: label.into(),
        enabled,
        activate: Box::new(f),
        ..Default::default()
    }
    .into()
}

fn label(text: impl Into<String>) -> ksni::MenuItem<StatusTray> {
    ksni::menu::StandardItem {
        label: text.into(),
        enabled: false,
        ..Default::default()
    }
    .into()
}

/// Date locale approximative (UTC) « JJ/MM HH:MM ».
fn short_date(ts: i64) -> String {
    let full = crate::commands::format_date(ts);
    // AAAA-MM-JJ HH:MM
    format!("{}/{} {}", &full[8..10], &full[5..7], &full[11..16])
}

impl ksni::Tray for StatusTray {
    fn id(&self) -> String {
        "nixos-flakes".into()
    }

    fn title(&self) -> String {
        "Gestion des flakes".into()
    }

    fn icon_name(&self) -> String {
        String::new()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        pixmaps(self.model.status.state)
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            icon_name: String::new(),
            icon_pixmap: pixmaps(self.model.status.state),
            title: "Gestion des flakes".into(),
            description: status_line(&self.model, now_unix()),
        }
    }

    /// Clic gauche : ouvre le tableau de bord.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.open("/");
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::SubMenu;
        let m = &self.model;
        let sys_busy = m.system_busy();
        let mut items = vec![label(status_line(m, now_unix()))];
        if !m.pending.is_empty() {
            items.push(
                SubMenu {
                    label: format!("Inputs en attente ({})", m.pending.len()),
                    submenu: m
                        .pending
                        .iter()
                        .map(|(repo, input)| label(format!("{repo} : {input}")))
                        .collect(),
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(ksni::MenuItem::Separator);
        items.push(item("Vérifier maintenant", !m.checking(), |t| {
            t.submit(JobSpec::Check { repo: None });
        }));
        items.push(item("Mettre à jour", !sys_busy, |t| {
            t.submit(JobSpec::Update {
                repo: None,
                inputs: vec![],
                commit: false,
            });
        }));
        items.push(item("Appliquer", !sys_busy, |t| {
            t.submit(JobSpec::Apply { mode: Mode::Switch });
        }));
        items.push(item(
            "Mettre à niveau (mise à jour + application)",
            !sys_busy,
            |t| {
                t.submit(JobSpec::Upgrade {});
            },
        ));
        items.push(item("Synchroniser", !sys_busy, |t| {
            t.submit(JobSpec::Sync { repo: None });
        }));
        items.push(ksni::MenuItem::Separator);
        let priv_busy = m.privileged_busy();
        let mut gens: Vec<ksni::MenuItem<Self>> = m
            .generations
            .iter()
            .map(|g| {
                let mut marks = Vec::new();
                if g.current {
                    marks.push("active");
                }
                if g.booted {
                    marks.push("démarrage");
                }
                let text = format!(
                    "{} · {}{}",
                    g.number,
                    short_date(g.date),
                    if marks.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", marks.join(", "))
                    }
                );
                let n = g.number;
                item(text, !g.current && !priv_busy, move |t| {
                    t.submit(JobSpec::SwitchTo { generation: n });
                })
            })
            .collect();
        gens.push(ksni::MenuItem::Separator);
        gens.push(item("Revenir à la précédente", !priv_busy, |t| {
            t.submit(JobSpec::Rollback {});
        }));
        gens.push(item("Toutes les générations…", true, |t| {
            t.open("/generations")
        }));
        items.push(
            SubMenu {
                label: "Générations".into(),
                submenu: gens,
                ..Default::default()
            }
            .into(),
        );
        items.push(ksni::MenuItem::Separator);
        items.push(item("Ouvrir le tableau de bord", true, |t| t.open("/")));
        items.push(item(
            "Ouvrir un terminal dans le dépôt système",
            true,
            |t| {
                t.terminal();
            },
        ));
        if m.timer.installed {
            items.push(ksni::MenuItem::Separator);
            let next = match (m.timer.active, m.timer.next_run) {
                (true, Some(t)) => {
                    format!(
                        "Mise à niveau automatique : {}",
                        crate::commands::format_date(t)
                    ) + " (UTC)"
                }
                (true, None) => "Mise à niveau automatique : active".into(),
                (false, _) => "Mise à niveau automatique : suspendue".into(),
            };
            items.push(label(next));
            if m.timer.active {
                items.push(item("Suspendre jusqu'à la prochaine session", true, |t| {
                    t.toggle_timer(false);
                }));
            } else {
                items.push(item("Reprendre", true, |t| t.toggle_timer(true)));
            }
        }
        items
    }
}

/// Analyse de `systemctl --user show <minuteur> -p LoadState -p ActiveState
/// -p NextElapseUSecRealtime --timestamp=unix`.
pub fn parse_timer(text: &str) -> TimerInfo {
    let mut info = TimerInfo::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "LoadState" => info.installed = v == "loaded",
            "ActiveState" => info.active = v == "active",
            "NextElapseUSecRealtime" => {
                info.next_run = v.trim().strip_prefix('@').and_then(|n| n.parse().ok());
            }
            _ => {}
        }
    }
    if !info.active {
        info.next_run = None;
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions() {
        let mut s = DaemonStatus::default();
        assert_eq!(describe(&s), "Pas encore vérifié");
        s.state = StateKind::Updates;
        s.updates = 1;
        assert_eq!(describe(&s), "1 mise à jour disponible");
        s.updates = 3;
        assert_eq!(describe(&s), "3 mises à jour disponibles");
        s.state = StateKind::Error;
        s.message = Some("boom\nsuite".into());
        assert_eq!(describe(&s), "Erreur : boom");
        s.checking = true;
        assert_eq!(describe(&s), "Vérification en cours…");
    }

    #[test]
    fn status_line_shows_age_or_running_job() {
        let mut m = TrayModel::default();
        m.status.state = StateKind::Updates;
        m.status.updates = 3;
        m.status.checked_at = Some(1000);
        assert_eq!(
            status_line(&m, 1000 + 12 * 60),
            "3 mises à jour disponibles · vérifié il y a 12 min"
        );
        let mut job: JobSnapshot = serde_json::from_value(serde_json::json!({
            "id": "1-1", "kind": "apply", "label": "Application (switch)",
            "spec": {"kind": "apply", "mode": "switch"}, "repo": null, "repo_id": null,
            "state": "running", "origin": "tray", "created_at": 1, "started_at": 1,
            "finished_at": null, "progress": {"phase": null, "percent": 42, "detail": null, "current": null},
            "cancellable": true, "cancel_requested": false, "summary": null, "error": null,
            "piste": null, "result": null, "log_lines": 0
        }))
        .unwrap();
        m.jobs.push(job.clone());
        assert_eq!(status_line(&m, 2000), "Application (switch) · 42 %");
        assert!(m.system_busy() && m.privileged_busy());
        job.progress.percent = None;
        m.jobs = vec![job];
        assert_eq!(status_line(&m, 2000), "Application (switch)…");
    }

    #[test]
    fn timer_parsing() {
        let t = parse_timer(
            "LoadState=loaded\nActiveState=active\nNextElapseUSecRealtime=@1766016000\n",
        );
        assert_eq!(
            t,
            TimerInfo {
                installed: true,
                active: true,
                next_run: Some(1_766_016_000)
            }
        );
        let t = parse_timer("LoadState=loaded\nActiveState=inactive\nNextElapseUSecRealtime=\n");
        assert!(t.installed && !t.active && t.next_run.is_none());
        assert!(!parse_timer("LoadState=not-found\n").installed);
    }

    #[test]
    fn colors_and_pixmaps() {
        assert_ne!(color(StateKind::UpToDate), color(StateKind::Error));
        assert_eq!(color(StateKind::Unknown), color(StateKind::UpToDate));
        let p = pixmaps(StateKind::Error);
        assert_eq!(p.len(), SIZES.len());
        assert_eq!(p[1].data.len(), 22 * 22 * 4);
        assert_eq!(short_date(0), "01/01 00:00");
    }
}
