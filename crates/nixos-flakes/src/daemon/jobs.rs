//! Jobs du démon : file d'attente, exécution sur un thread bloquant, journal, annulation,
//! diffusion (throttlée) des journaux et de la progression.
//!
//! Règles : un seul job actif par dépôt (et une seule vérification par portée) ; les jobs
//! privilégiés sont sérialisés entre eux (sémaphore : le suivant attend à l'état `queued`).
//! Le verrou inter-processus du dépôt (`repo_lock`) reste pris par l'exécutant, ce qui protège
//! aussi des opérations lancées hors du démon. Les jobs continuent sans navigateur connecté.

use super::app::{lock, App, CheckResult};
use super::events::Event;
use super::http::error::ApiError;
use nixos_flakes_core::cancel;
use nixos_flakes_core::config::Config;
use nixos_flakes_core::daemon::{now_unix, UpgradeRecord};
use nixos_flakes_core::helper::sanitize_line;
use nixos_flakes_core::jobs::{
    self as core_jobs, Finish, JobSnapshot, JobSpec, JobState, LogRing, Progress,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Jobs terminés gardés en mémoire.
const KEEP_FINISHED: usize = 100;
/// Période de diffusion des journaux et de la progression (≤ 10 événements/s par job).
pub const FLUSH_PERIOD: Duration = Duration::from_millis(100);

/// Contexte d'exécution d'un job (dépôt résolu, configuration courante).
#[derive(Debug, Clone)]
pub struct RunCtx {
    pub spec: JobSpec,
    /// Dépôt résolu (`None` : aucun, ou tous les dépôts surveillés pour `check`).
    pub repo: Option<PathBuf>,
    pub config: Result<Config, String>,
}

/// Conséquence d'un job sur l'état du démon.
#[derive(Debug, Clone)]
pub enum Effect {
    /// Résultats de vérification (`full` : tous les dépôts surveillés).
    Checked {
        results: Vec<CheckResult>,
        full: bool,
        config_error: Option<String>,
    },
    /// Inputs mis à jour (vide : tous).
    Updated { repo: PathBuf, names: Vec<String> },
    /// État git ou fichiers changés.
    ReposChanged(Vec<PathBuf>),
    /// Générations du système changées.
    SystemChanged,
    /// Issue d'une mise à niveau (fichier d'état écrit par le démon).
    Upgrade(UpgradeRecord),
}

/// Résultat d'un exécutant.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub finish: Finish,
    pub effects: Vec<Effect>,
}

impl Outcome {
    pub fn new(finish: Finish) -> Self {
        Outcome {
            finish,
            effects: Vec::new(),
        }
    }

    pub fn with(mut self, effect: Effect) -> Self {
        self.effects.push(effect);
        self
    }
}

/// Exécute un job (synchrone, sur un thread bloquant, dans une portée d'annulation).
pub trait Runner: Send + Sync + 'static {
    fn run(&self, ctx: &RunCtx, io: &JobIo) -> Outcome;
}

/// Un job en mémoire.
pub struct JobEntry {
    pub id: String,
    snap: Mutex<JobSnapshot>,
    ring: Mutex<LogRing>,
    /// Lignes pas encore diffusées ni écrites sur disque.
    pending: Mutex<Vec<(u64, String)>>,
    file: Mutex<Option<std::fs::File>>,
    pub cancel: Arc<AtomicBool>,
    progress_dirty: AtomicBool,
    conflict: Option<String>,
}

impl JobEntry {
    pub fn snapshot(&self) -> JobSnapshot {
        let mut s = lock(&self.snap).clone();
        s.log_lines = lock(&self.ring).next_seq();
        s
    }

    /// Lignes en mémoire à partir de `since` : (numéro de la première, prochain numéro, lignes).
    pub fn log_since(&self, since: u64) -> (u64, u64, Vec<String>) {
        let ring = lock(&self.ring);
        let (start, lines) = ring.since(since);
        (start, ring.next_seq(), lines)
    }

    fn active(&self) -> bool {
        !lock(&self.snap).state.is_final()
    }
}

/// Accès de l'exécutant à son job.
pub struct JobIo {
    entry: Arc<JobEntry>,
}

impl JobIo {
    /// Ajoute une ligne au journal (nettoyée des séquences de terminal).
    pub fn line(&self, line: &str) {
        let l = sanitize_line(line);
        let mut ring = lock(&self.entry.ring);
        let seq = ring.next_seq();
        ring.push(l.clone());
        lock(&self.entry.pending).push((seq, l));
    }

    /// Modifie la progression (diffusée au prochain cycle).
    pub fn progress(&self, f: impl FnOnce(&mut Progress)) {
        let mut s = lock(&self.entry.snap);
        let before = s.progress.clone();
        f(&mut s.progress);
        if s.progress != before {
            self.entry.progress_dirty.store(true, Ordering::Release);
        }
    }

    pub fn cancel_requested(&self) -> bool {
        self.entry.cancel.load(Ordering::Acquire)
    }

    pub fn id(&self) -> &str {
        &self.entry.id
    }
}

/// Table des jobs.
pub struct JobTable {
    jobs: Mutex<VecDeque<Arc<JobEntry>>>,
    counter: AtomicU64,
    privileged: tokio::sync::Semaphore,
}

impl Default for JobTable {
    fn default() -> Self {
        JobTable {
            jobs: Mutex::new(VecDeque::new()),
            counter: AtomicU64::new(1),
            privileged: tokio::sync::Semaphore::new(1),
        }
    }
}

impl JobTable {
    /// Jobs, du plus récent au plus ancien.
    pub fn list(&self) -> Vec<JobSnapshot> {
        lock(&self.jobs)
            .iter()
            .rev()
            .map(|j| j.snapshot())
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Arc<JobEntry>> {
        lock(&self.jobs).iter().find(|j| j.id == id).cloned()
    }

    /// Jobs actifs (en attente ou en cours).
    pub fn active(&self) -> Vec<JobSnapshot> {
        lock(&self.jobs)
            .iter()
            .filter(|j| j.active())
            .map(|j| j.snapshot())
            .collect()
    }
}

/// Ajoute un job et oublie les plus anciens jobs terminés au-delà de la limite.
fn insert_locked(jobs: &mut VecDeque<Arc<JobEntry>>, entry: Arc<JobEntry>) {
    {
        jobs.push_back(entry);
        let finished = jobs.iter().filter(|j| !j.active()).count();
        let mut excess = finished.saturating_sub(KEEP_FINISHED);
        jobs.retain(|j| {
            if excess > 0 && !j.active() {
                excess -= 1;
                false
            } else {
                true
            }
        });
    }
}

/// Clé de conflit : deux jobs actifs de même clé sont refusés.
fn conflict_key(spec: &JobSpec, repo: Option<&PathBuf>) -> Option<String> {
    let path = repo.map(|r| super::app::canon(r).display().to_string());
    match spec {
        JobSpec::Check { .. } => Some(format!("check:{}", path.unwrap_or_else(|| "*".into()))),
        _ => path.map(|p| format!("repo:{p}")),
    }
}

impl App {
    /// Crée et lance un job (doit être appelé dans le runtime tokio). Erreurs : 400 (requête
    /// invalide), 409 (opération déjà en cours sur ce dépôt).
    pub fn submit(self: &Arc<Self>, spec: JobSpec, origin: &str) -> Result<JobSnapshot, ApiError> {
        spec.validate()
            .map_err(|e| ApiError::bad_request(e, None))?;
        let config = self.config();
        let mut spec = spec;
        let repo: Option<PathBuf> = if spec.takes_repo() {
            match (spec.repo(), &spec) {
                (Some(p), _) => Some(p.to_path_buf()),
                (None, JobSpec::Check { .. }) => None,
                (None, _) => {
                    let sys = config
                        .as_ref()
                        .ok()
                        .and_then(Config::system_repo_resolved)
                        .ok_or_else(|| {
                            ApiError::bad_request(
                                "aucun dépôt système défini",
                                Some(nixos_flakes_core::config::SYSTEM_REPO_HINT),
                            )
                        })?;
                    spec.set_repo(sys.path.clone());
                    Some(sys.path)
                }
            }
        } else if spec.uses_system_target() {
            nixos_flakes_core::helper::system_target()
                .ok()
                .map(|t| t.repo)
        } else {
            None
        };
        let conflict = conflict_key(&spec, repo.as_ref());
        let mut jobs = lock(&self.jobs.jobs);
        if let Some(key) = &conflict {
            if let Some(other) = jobs
                .iter()
                .find(|j| j.active() && j.conflict.as_deref() == Some(key))
            {
                let s = other.snapshot();
                return Err(ApiError::conflict(
                    format!(
                        "une opération est déjà en cours sur ce dépôt : {} (job {})",
                        s.label, s.id
                    ),
                    Some("attendez sa fin ou annulez-la, puis relancez."),
                ));
            }
        }
        let id = core_jobs::new_id(
            now_unix(),
            self.jobs.counter.fetch_add(1, Ordering::Relaxed),
        );
        let snap = JobSnapshot {
            id: id.clone(),
            kind: spec.kind().into(),
            label: spec.label(),
            repo: repo.as_ref().map(|r| r.display().to_string()),
            repo_id: repo.as_deref().map(nixos_flakes_core::status::repo_id),
            spec: spec.clone(),
            state: JobState::Queued,
            origin: origin.into(),
            created_at: now_unix(),
            started_at: None,
            finished_at: None,
            progress: Progress::default(),
            cancellable: spec.is_cancellable(),
            cancel_requested: false,
            summary: None,
            error: None,
            piste: None,
            result: None,
            log_lines: 0,
        };
        let file = self.log_store.as_ref().and_then(|s| match s.create(&id) {
            Ok(f) => Some(f),
            Err(e) => {
                eprintln!("journal du job {id} : {e}");
                None
            }
        });
        let entry = Arc::new(JobEntry {
            id,
            snap: Mutex::new(snap),
            ring: Mutex::new(LogRing::default()),
            pending: Mutex::new(Vec::new()),
            file: Mutex::new(file),
            cancel: Arc::new(AtomicBool::new(false)),
            progress_dirty: AtomicBool::new(false),
            conflict,
        });
        insert_locked(&mut jobs, entry.clone());
        drop(jobs);
        let snapshot = entry.snapshot();
        self.bus.emit(Event::Job(Box::new(snapshot.clone())));
        self.tray_refresh.notify_one();
        let ctx = RunCtx { spec, repo, config };
        tokio::spawn(run_job(self.clone(), entry, ctx));
        Ok(snapshot)
    }

    /// Demande l'annulation d'un job. 404 inconnu, 409 terminé ou non annulable en cours.
    pub fn cancel_job(&self, id: &str) -> Result<JobSnapshot, ApiError> {
        let entry = self
            .jobs
            .get(id)
            .ok_or_else(|| ApiError::not_found(format!("job inconnu : {id}")))?;
        {
            let mut s = lock(&entry.snap);
            match s.state {
                JobState::Queued => {}
                JobState::Running if s.cancellable => {}
                JobState::Running => {
                    return Err(ApiError::conflict(
                        "cette opération ne peut pas être annulée sans risque",
                        Some("attendez sa fin."),
                    ))
                }
                _ => return Err(ApiError::conflict("ce job est déjà terminé", None)),
            }
            s.cancel_requested = true;
        }
        entry.cancel.store(true, Ordering::Release);
        let snap = entry.snapshot();
        self.bus.emit(Event::Job(Box::new(snap.clone())));
        Ok(snap)
    }

    /// Diffuse les lignes en attente et la progression de chaque job actif.
    pub fn flush_jobs(&self) {
        let entries: Vec<Arc<JobEntry>> = lock(&self.jobs.jobs).iter().cloned().collect();
        for e in entries {
            self.flush_entry(&e);
        }
    }

    fn flush_entry(&self, e: &JobEntry) {
        let batch = std::mem::take(&mut *lock(&e.pending));
        if let Some(&(start, _)) = batch.first() {
            let lines: Vec<String> = batch.into_iter().map(|(_, l)| l).collect();
            if let Some(f) = lock(&e.file).as_mut() {
                core_jobs::append_lines(f, &lines);
            }
            self.bus.emit(Event::Log {
                job: e.id.clone(),
                start,
                lines,
            });
        }
        if e.progress_dirty.swap(false, Ordering::AcqRel) {
            self.bus.emit(Event::Job(Box::new(e.snapshot())));
            self.tray_refresh.notify_one();
        }
    }

    fn set_state(&self, e: &JobEntry, f: impl FnOnce(&mut JobSnapshot)) {
        f(&mut lock(&e.snap));
        self.bus.emit(Event::Job(Box::new(e.snapshot())));
        self.tray_refresh.notify_one();
    }

    fn finish_job(self: &Arc<Self>, e: &JobEntry, outcome: Outcome) {
        self.flush_entry(e);
        let finish = outcome.finish;
        self.set_state(e, |s| {
            s.state = finish.state();
            s.finished_at = Some(now_unix());
            match &finish {
                Finish::Succeeded { summary, data } => {
                    s.summary = Some(summary.clone());
                    s.result = (!data.is_null()).then(|| data.clone());
                    if s.progress.percent.is_some() {
                        s.progress.percent = Some(100);
                    }
                }
                Finish::RolledBack { error, data } => {
                    s.error = Some(error.clone());
                    s.piste = Some(
                        "corrigez la cause puis relancez ; la génération précédente est active."
                            .into(),
                    );
                    s.result = (!data.is_null()).then(|| data.clone());
                }
                Finish::Failed { error, piste } => {
                    s.error = Some(error.clone());
                    s.piste = piste.clone();
                }
                Finish::Cancelled => s.summary = Some("Annulé.".into()),
            }
        });
        *lock(&e.file) = None;
        for effect in outcome.effects {
            self.apply_effect(effect);
        }
        let snap = e.snapshot();
        if self.notifications && should_notify(&snap) {
            let app = self.clone();
            tokio::task::spawn_blocking(move || notify_end(&app, &snap));
        }
    }

    fn apply_effect(self: &Arc<Self>, effect: Effect) {
        match effect {
            Effect::Checked {
                results,
                full,
                config_error,
            } => self.record_check(results, full, config_error),
            Effect::Updated { repo, names } => self.record_update(&repo, &names),
            Effect::ReposChanged(paths) => self.bus.emit(Event::Repos(
                paths
                    .iter()
                    .map(|p| nixos_flakes_core::status::repo_id(p))
                    .collect(),
            )),
            Effect::SystemChanged => {
                self.bus.emit(Event::Generations);
                let app = self.clone();
                tokio::task::spawn_blocking(move || app.refresh_generations());
                // Nouvelle génération : si elle installe une autre version du démon, il se
                // relance de lui-même une fois les jobs terminés (le module ne le redémarre pas
                // pendant l'activation, ce qui couperait le job en cours).
                let app = self.clone();
                tokio::spawn(async move { app.restart_if_upgraded().await });
            }
            Effect::Upgrade(record) => {
                if let Some(path) = nixos_flakes_core::daemon::status_file_path() {
                    if let Err(e) = nixos_flakes_core::daemon::write_upgrade_record(&path, &record)
                    {
                        eprintln!("état de la mise à niveau non enregistré : {e}");
                    }
                }
                self.set_upgrade_record(Some(record));
            }
        }
    }

    /// Relance le démon (par systemd) si le binaire de son unité n'est plus le sien, une fois
    /// aucun job actif et après un délai laissant les clients lire l'état final.
    async fn restart_if_upgraded(self: Arc<Self>) {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if self.jobs.active().is_empty() {
                break;
            }
        }
        let differs = tokio::task::spawn_blocking(unit_binary_differs)
            .await
            .unwrap_or(false);
        if differs {
            eprintln!("nouvelle version du démon installée : redémarrage.");
            let _ = std::process::Command::new("systemctl")
                .args(["--user", "restart", "--no-block", UNIT])
                .status();
        }
    }

    /// Relit les générations du système (pour l'icône d'état).
    pub fn refresh_generations(&self) {
        if let Ok(g) = nixos_flakes_core::generations::list() {
            *lock(&self.generations) = g;
            self.tray_refresh.notify_one();
        }
    }
}

/// Notification de fin : tout échec ; les succès sauf pour un job lancé depuis la CLI (déjà
/// affiché dans le terminal), hors mise à niveau (minuteur). Vérification et récupération ne
/// sont notifiées que lancées depuis l'icône d'état : c'est alors le seul retour visible.
fn should_notify(s: &JobSnapshot) -> bool {
    match s.state {
        JobState::Succeeded => {
            if matches!(s.kind.as_str(), "check" | "fetch") {
                s.origin == "tray"
            } else {
                s.origin != "cli" || s.kind == "upgrade"
            }
        }
        JobState::Failed | JobState::RolledBack => true,
        _ => false,
    }
}

fn notify_end(app: &Arc<App>, s: &JobSnapshot) {
    let (title, critical) = match s.state {
        JobState::Succeeded => (format!("{} : terminé", s.label), false),
        JobState::RolledBack => (format!("{} : échec, retour arrière", s.label), true),
        _ => (format!("{} : échec", s.label), true),
    };
    let body = s
        .summary
        .as_deref()
        .or(s.error.as_deref())
        .and_then(|b| b.lines().next())
        .unwrap_or_default()
        .to_string();
    if nixos_flakes_core::notify::desktop_with_action(&title, &body, critical, "Ouvrir") {
        if let Err(e) = super::open_page(app, &format!("/jobs/{}", s.id)) {
            eprintln!("ouverture du tableau de bord : {e}");
        }
    }
}

async fn run_job(app: Arc<App>, entry: Arc<JobEntry>, ctx: RunCtx) {
    let privileged = ctx.spec.is_privileged();
    let _permit = if privileged {
        loop {
            tokio::select! {
                p = app.jobs.privileged.acquire() => break p.ok(),
                () = tokio::time::sleep(Duration::from_millis(200)) => {
                    if entry.cancel.load(Ordering::Acquire) {
                        app.finish_job(&entry, Outcome::new(Finish::Cancelled));
                        return;
                    }
                }
            }
        }
    } else {
        None
    };
    if entry.cancel.load(Ordering::Acquire) {
        app.finish_job(&entry, Outcome::new(Finish::Cancelled));
        return;
    }
    app.set_state(&entry, |s| {
        s.state = JobState::Running;
        s.started_at = Some(now_unix());
    });
    let runner = app.runner.clone();
    let io = JobIo {
        entry: entry.clone(),
    };
    let flag = entry.cancel.clone();
    let res =
        tokio::task::spawn_blocking(move || cancel::scope(flag, || runner.run(&ctx, &io))).await;
    let outcome = res.unwrap_or_else(|e| {
        Outcome::new(Finish::Failed {
            error: format!("le job s'est interrompu : {e}"),
            piste: None,
        })
    });
    app.finish_job(&entry, outcome);
}

/// Boucle de diffusion (toutes les 100 ms).
pub async fn flush_loop(app: Arc<App>) {
    let mut tick = tokio::time::interval(FLUSH_PERIOD);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        app.flush_jobs();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::daemon::events::Numbered;
    use nixos_flakes_core::helper::Mode;

    /// Exécutant factice : écrit des lignes, attend l'annulation si demandé.
    pub struct Fake;

    impl Runner for Fake {
        fn run(&self, ctx: &RunCtx, io: &JobIo) -> Outcome {
            match &ctx.spec {
                JobSpec::Fetch { .. } => {
                    for i in 0..30 {
                        io.line(&format!("ligne \x1b[31m{i}\x1b[0m"));
                    }
                    io.progress(|p| p.phase = Some("Récupération…".into()));
                    Outcome::new(Finish::Succeeded {
                        summary: "ok".into(),
                        data: serde_json::json!({"n": 30}),
                    })
                    .with(Effect::ReposChanged(vec![]))
                }
                // Attend l'annulation (au plus 5 s).
                JobSpec::Sync { .. } | JobSpec::Apply { .. } | JobSpec::Rollback {} => {
                    for _ in 0..200 {
                        if io.cancel_requested() {
                            return Outcome::new(Finish::Cancelled);
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Outcome::new(Finish::Failed {
                        error: "pas annulé".into(),
                        piste: None,
                    })
                }
                _ => Outcome::new(Finish::Failed {
                    error: "échec simulé".into(),
                    piste: Some("piste".into()),
                }),
            }
        }
    }

    pub fn test_app() -> (Arc<App>, tempfile::TempDir) {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("depot");
        std::fs::create_dir(&repo).unwrap();
        std::fs::write(repo.join("flake.nix"), "{}").unwrap();
        let cfg = d.path().join("config.toml");
        std::fs::write(
            &cfg,
            format!(
                "system_repo = {:?}\nscan_roots = []\n",
                repo.display().to_string()
            ),
        )
        .unwrap();
        let store = nixos_flakes_core::jobs::LogStore::new(d.path().join("jobs"), 50);
        (App::new(cfg, Arc::new(Fake), Some(store), false), d)
    }

    pub async fn wait_final(app: &App, id: &str) -> JobSnapshot {
        for _ in 0..1000 {
            let s = app.jobs.get(id).unwrap().snapshot();
            if s.state.is_final() {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("job {id} jamais terminé");
    }

    fn drain(rx: &mut tokio::sync::broadcast::Receiver<Arc<Numbered>>) -> Vec<Arc<Numbered>> {
        let mut v = Vec::new();
        while let Ok(e) = rx.try_recv() {
            v.push(e);
        }
        v
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn lifecycle_log_and_events() {
        let (app, d) = test_app();
        let mut rx = app.bus.subscribe();
        let s = app.submit(JobSpec::Fetch { repo: None }, "cli").unwrap();
        assert_eq!(s.state, JobState::Queued);
        assert_eq!(
            s.repo.as_deref(),
            Some(d.path().join("depot").to_str().unwrap())
        );
        let done = wait_final(&app, &s.id).await;
        assert_eq!(done.state, JobState::Succeeded);
        assert_eq!(done.result, Some(serde_json::json!({"n": 30})));
        assert_eq!(done.log_lines, 30);
        assert_eq!(done.progress.phase.as_deref(), Some("Récupération…"));
        let (start, next, lines) = app.jobs.get(&s.id).unwrap().log_since(28);
        assert_eq!((start, next), (28, 30));
        assert_eq!(lines, ["ligne 28", "ligne 29"], "séquences ANSI retirées");
        // Journal complet sur disque.
        let full = app.log_store.as_ref().unwrap().read(&s.id).unwrap();
        assert_eq!(full.lines().count(), 30);
        // Événements : job (queued, running, …, succeeded) et log groupé.
        let events = drain(&mut rx);
        let states: Vec<String> = events
            .iter()
            .filter_map(|e| match &e.event {
                Event::Job(j) => Some(format!("{:?}", j.state)),
                _ => None,
            })
            .collect();
        assert_eq!(states.first().map(String::as_str), Some("Queued"));
        assert!(states.contains(&"Running".to_string()));
        assert_eq!(states.last().map(String::as_str), Some("Succeeded"));
        let logs: Vec<usize> = events
            .iter()
            .filter_map(|e| match &e.event {
                Event::Log { lines, .. } => Some(lines.len()),
                _ => None,
            })
            .collect();
        assert_eq!(logs.iter().sum::<usize>(), 30);
        assert!(logs.len() <= 3, "lignes regroupées : {logs:?}");
        assert!(events.windows(2).all(|w| w[0].id < w[1].id));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failure_conflict_and_cancel() {
        let (app, _d) = test_app();
        let f = app.submit(JobSpec::Push { repo: None }, "cli").unwrap();
        let f = wait_final(&app, &f.id).await;
        assert_eq!(f.state, JobState::Failed);
        assert_eq!(f.piste.as_deref(), Some("piste"));
        assert!(app.cancel_job(&f.id).is_err(), "déjà terminé");

        let s = app.submit(JobSpec::Sync { repo: None }, "cli").unwrap();
        // Même dépôt : refusé.
        let e = app
            .submit(JobSpec::Fetch { repo: None }, "cli")
            .unwrap_err();
        assert_eq!(e.status, axum::http::StatusCode::CONFLICT);
        tokio::time::sleep(Duration::from_millis(50)).await;
        app.cancel_job(&s.id).unwrap();
        assert_eq!(wait_final(&app, &s.id).await.state, JobState::Cancelled);
        assert!(app.cancel_job("1-999").is_err());
        assert!(app
            .submit(JobSpec::SwitchTo { generation: 0 }, "cli")
            .is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn privileged_jobs_are_serialized_and_rollback_not_cancellable() {
        let (app, _d) = test_app();
        let a = app.submit(JobSpec::Rollback {}, "cli").unwrap();
        let b = app
            .submit(JobSpec::Apply { mode: Mode::Test }, "cli")
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            app.jobs.get(&a.id).unwrap().snapshot().state,
            JobState::Running
        );
        assert_eq!(
            app.jobs.get(&b.id).unwrap().snapshot().state,
            JobState::Queued
        );
        assert!(app.cancel_job(&a.id).is_err(), "rollback non annulable");
        // Un job en attente s'annule toujours.
        app.cancel_job(&b.id).unwrap();
        assert_eq!(wait_final(&app, &b.id).await.state, JobState::Cancelled);
        assert_eq!(wait_final(&app, &a.id).await.state, JobState::Failed);
        assert_eq!(app.jobs.list().len(), 2);
    }
}

/// Unité systemd utilisateur du démon (module NixOS).
const UNIT: &str = "nixos-flakes-daemon.service";

/// Vrai si l'unité du démon lance un autre binaire que celui en cours (nouvelle version
/// installée par une application). Faux si le démon ne tourne pas sous cette unité.
fn unit_binary_differs() -> bool {
    let Ok(own) = std::env::current_exe() else {
        return false;
    };
    let Ok(out) = std::process::Command::new("systemctl")
        .args(["--user", "show", "-p", "ExecStart", "-p", "MainPID", UNIT])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let main_pid = text
        .lines()
        .find_map(|l| l.strip_prefix("MainPID="))
        .and_then(|p| p.trim().parse::<u32>().ok());
    if main_pid != Some(std::process::id()) {
        return false;
    }
    exec_start_path(&text).is_some_and(|p| store_package(&p) != store_package(&own))
}

/// Chemin du programme dans la sortie `systemctl show -p ExecStart`
/// (`ExecStart={ path=/nix/store/… ; argv[]=… }`).
fn exec_start_path(show: &str) -> Option<std::path::PathBuf> {
    let line = show.lines().find_map(|l| l.strip_prefix("ExecStart="))?;
    let rest = &line[line.find("path=")? + 5..];
    let end = rest.find([' ', ';']).unwrap_or(rest.len());
    Some(std::path::PathBuf::from(&rest[..end]))
}

/// Dossier de paquet du store (`/nix/store/<hash>-nom`) d'un chemin, pour comparer deux
/// versions indépendamment du binaire enveloppé (`.nixos-flakes-wrapped`).
fn store_package(p: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut it = p.components();
    let mut out = std::path::PathBuf::new();
    for _ in 0..4 {
        out.push(it.next()?);
    }
    out.starts_with("/nix/store").then_some(out)
}

#[cfg(test)]
mod upgrade_restart_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn exec_start_path_parses_systemctl_show() {
        let s = "MainPID=42\nExecStart={ path=/nix/store/abc-nixos-flakes-0.1.0/bin/nixos-flakes ; argv[]=/nix/store/abc-nixos-flakes-0.1.0/bin/nixos-flakes daemon ; ignore_errors=no }\n";
        assert_eq!(
            exec_start_path(s),
            Some(PathBuf::from(
                "/nix/store/abc-nixos-flakes-0.1.0/bin/nixos-flakes"
            ))
        );
        assert_eq!(exec_start_path("MainPID=1\n"), None);
    }

    #[test]
    fn store_package_ignores_wrapper_name() {
        let a = store_package(Path::new("/nix/store/abc-nf-0.1.0/bin/nixos-flakes"));
        let b = store_package(Path::new(
            "/nix/store/abc-nf-0.1.0/bin/.nixos-flakes-wrapped",
        ));
        assert_eq!(a, b);
        assert_ne!(
            a,
            store_package(Path::new("/nix/store/def-nf-0.1.0/bin/nixos-flakes"))
        );
        assert_eq!(
            store_package(Path::new("/home/x/target/debug/nixos-flakes")),
            None
        );
    }
}
