//! État partagé du démon : configuration, état global, cache des dépôts (dernière
//! vérification), jobs, tableau de bord, données de l'icône d'état.

use super::events::{Bus, Event};
use super::jobs::{JobTable, Runner};
use nixos_flakes_core::config::Config;
use nixos_flakes_core::daemon::{CheckSummary, DaemonStatus, UpgradeRecord};
use nixos_flakes_core::generations::Generation;
use nixos_flakes_core::jobs::LogStore;
use nixos_flakes_core::lock::InputChange;
use nixos_flakes_core::notify;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;
use tokio::sync::Notify;

/// Verrou récupéré même empoisonné : chaque état protégé reste cohérent (remplacé en bloc).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Chemin canonique (tel quel s'il n'existe pas).
pub fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Mises à jour en attente par dépôt (seulement les dépôts vérifiés sans erreur).
pub type Pending = HashMap<PathBuf, Vec<InputChange>>;

/// Résultat de la vérification d'un dépôt.
pub type CheckResult = (PathBuf, Result<Vec<InputChange>, String>);

/// Configuration relue seulement quand la date de modification du fichier change ; une
/// configuration illisible est signalée une seule fois (pas à chaque tick).
pub struct ConfigCache {
    path: PathBuf,
    seen: bool,
    mtime: Option<SystemTime>,
    loaded: Result<Config, String>,
}

pub fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl ConfigCache {
    pub fn new(path: PathBuf) -> Self {
        ConfigCache {
            path,
            seen: false,
            mtime: None,
            loaded: Ok(Config::default()),
        }
    }

    /// Configuration courante (rechargée si le fichier a changé).
    pub fn get(&mut self) -> Result<Config, String> {
        let now = mtime(&self.path);
        if !self.seen || now != self.mtime {
            self.seen = true;
            self.mtime = now;
            self.loaded = Config::load(&self.path).map_err(|e| e.to_string());
            if let Err(e) = &self.loaded {
                eprintln!("configuration illisible, vérifications suspendues : {e}");
            }
        }
        self.loaded.clone()
    }
}

/// Dernier état connu d'un dépôt.
#[derive(Debug, Clone, Default)]
pub struct RepoEntry {
    /// `None` : jamais vérifié avec succès.
    pub pending: Option<Vec<InputChange>>,
    pub error: Option<String>,
    pub checked_at: Option<i64>,
}

/// Cache des vérifications et du scan.
#[derive(Debug, Default)]
pub struct RepoCache {
    /// Par chemin canonique.
    pub entries: HashMap<PathBuf, RepoEntry>,
    /// Dépôts détectés par le dernier scan (`None` : pas encore scanné).
    pub scanned: Option<Vec<PathBuf>>,
    /// Vérification complète en cours.
    pub checking: bool,
    /// Au moins une vérification a abouti (ou échoué) depuis le démarrage.
    pub any_check: bool,
    /// Configuration illisible lors de la dernière vérification complète.
    pub config_error: Option<String>,
    /// Mises à jour déjà signalées par notification.
    pub known: Option<Pending>,
}

/// Informations sur le minuteur de la mise à niveau automatique.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct TimerInfo {
    /// Le minuteur utilisateur existe (`services.nixos-flakes.interval` défini).
    pub installed: bool,
    /// Le minuteur est actif (non suspendu).
    pub active: bool,
    /// Prochaine exécution (Unix, secondes).
    pub next_run: Option<i64>,
}

/// État du serveur HTTP.
#[derive(Debug, Clone, Default)]
pub struct DashboardState {
    /// `http://127.0.0.1:<port>` quand le serveur écoute.
    pub url: Option<String>,
    /// Port écouté (ou tenté).
    pub port: u16,
    pub error: Option<String>,
    pub piste: Option<String>,
    /// Secrets du serveur (pour fabriquer un lien d'ouverture depuis l'icône).
    pub security: Option<Arc<super::http::security::Security>>,
}

/// État partagé du démon.
pub struct App {
    pub config_path: PathBuf,
    config: Mutex<ConfigCache>,
    status: Mutex<DaemonStatus>,
    upgrade: Mutex<Option<UpgradeRecord>>,
    /// Demande de mise à jour de l'icône d'état.
    pub tray_refresh: Notify,
    pub cache: Mutex<RepoCache>,
    pub bus: Bus,
    pub jobs: JobTable,
    pub runner: Arc<dyn Runner>,
    pub log_store: Option<LogStore>,
    pub dashboard: Mutex<DashboardState>,
    pub generations: Mutex<Vec<Generation>>,
    pub timer: Mutex<TimerInfo>,
    /// Envoie des notifications de bureau (faux dans les tests).
    pub notifications: bool,
}

impl App {
    pub fn new(
        config_path: PathBuf,
        runner: Arc<dyn Runner>,
        log_store: Option<LogStore>,
        notifications: bool,
    ) -> Arc<App> {
        Arc::new(App {
            config: Mutex::new(ConfigCache::new(config_path.clone())),
            config_path,
            status: Mutex::new(DaemonStatus::default()),
            upgrade: Mutex::new(None),
            tray_refresh: Notify::new(),
            cache: Mutex::new(RepoCache::default()),
            bus: Bus::default(),
            jobs: JobTable::default(),
            runner,
            log_store,
            dashboard: Mutex::new(DashboardState::default()),
            generations: Mutex::new(Vec::new()),
            timer: Mutex::new(TimerInfo::default()),
            notifications,
        })
    }

    /// Configuration courante (relue si le fichier a changé).
    pub fn config(&self) -> Result<Config, String> {
        lock(&self.config).get()
    }

    /// État global courant.
    pub fn status(&self) -> DaemonStatus {
        lock(&self.status).clone()
    }

    pub fn set_upgrade_record(&self, record: Option<UpgradeRecord>) {
        *lock(&self.upgrade) = record;
        self.recompute_status();
    }

    pub fn set_checking(&self, checking: bool) {
        lock(&self.cache).checking = checking;
        self.recompute_status();
    }

    /// Dépôts surveillés : dépôt système résolu et dépôts suivis.
    pub fn monitored(config: &Config) -> Vec<PathBuf> {
        let mut repos: Vec<PathBuf> = config
            .system_repo_resolved()
            .into_iter()
            .map(|r| r.path)
            .collect();
        repos.extend(config.tracked.iter().cloned());
        repos
    }

    /// Résumé de la dernière vérification des dépôts surveillés.
    fn summary(cache: &RepoCache, config: Option<&Config>) -> Option<CheckSummary> {
        if !cache.any_check {
            return None;
        }
        let monitored: Vec<PathBuf> = config
            .map(App::monitored)
            .unwrap_or_default()
            .iter()
            .map(|p| canon(p))
            .collect();
        let mut s = CheckSummary {
            error: cache.config_error.clone(),
            ..CheckSummary::default()
        };
        for repo in &monitored {
            let Some(e) = cache.entries.get(repo) else {
                continue;
            };
            let n = e.pending.as_ref().map_or(0, Vec::len);
            s.updates = s
                .updates
                .saturating_add(u32::try_from(n).unwrap_or(u32::MAX));
            if s.error.is_none() {
                if let Some(err) = &e.error {
                    s.error = Some(format!("{} : {err}", repo.display()));
                }
            }
            s.checked_at = s.checked_at.max(e.checked_at.unwrap_or(0));
        }
        if s.checked_at == 0 {
            s.checked_at = nixos_flakes_core::daemon::now_unix();
        }
        Some(s)
    }

    /// Recalcule l'état global ; s'il a changé, le diffuse et rafraîchit l'icône.
    pub fn recompute_status(&self) {
        let config = self.config().ok();
        let (summary, checking) = {
            let cache = lock(&self.cache);
            (App::summary(&cache, config.as_ref()), cache.checking)
        };
        let upgrade = lock(&self.upgrade).clone();
        let new = DaemonStatus::combine(summary.as_ref(), upgrade, checking);
        {
            let mut cur = lock(&self.status);
            if *cur == new {
                return;
            }
            *cur = new.clone();
        }
        self.bus.emit(Event::Status(new));
        self.tray_refresh.notify_one();
    }

    /// Enregistre le résultat d'une vérification ; `full` : tous les dépôts surveillés ont été
    /// vérifiés (les disparus sont oubliés des notifications). Notifie les mises à jour jamais
    /// signalées depuis le démarrage.
    pub fn record_check(
        &self,
        results: Vec<CheckResult>,
        full: bool,
        config_error: Option<String>,
    ) {
        let now = nixos_flakes_core::daemon::now_unix();
        let mut fresh = Pending::new();
        let mut failed = Vec::new();
        let mut ids = Vec::new();
        // Vérification partielle ou configuration illisible : rien n'est oublié.
        let keep_all = !full || config_error.is_some();
        let new = {
            let mut cache = lock(&self.cache);
            cache.any_check = true;
            if full {
                cache.config_error = config_error;
            }
            for (path, res) in results {
                let key = canon(&path);
                ids.push(nixos_flakes_core::status::repo_id(&key));
                let entry = cache.entries.entry(key.clone()).or_default();
                entry.checked_at = Some(now);
                match res {
                    Ok(changes) => {
                        entry.pending = Some(changes.clone());
                        entry.error = None;
                        fresh.insert(key, changes);
                    }
                    Err(e) => {
                        entry.error = Some(e);
                        failed.push(key);
                    }
                }
            }
            let known = cache.known.take().unwrap_or_default();
            let new = new_updates(&known, &fresh);
            // Les dépôts en échec (et, si la vérification est partielle, ceux qui n'ont pas été
            // vérifiés) gardent leur entrée précédente.
            let mut next = fresh;
            for (repo, changes) in known {
                if keep_all || failed.contains(&repo) {
                    next.entry(repo).or_insert(changes);
                }
            }
            cache.known = Some(next);
            new
        };
        if !new.is_empty() && self.notifications {
            let (title, body) = notify::updates_text(&new);
            tokio::task::spawn_blocking(move || notify::desktop(&title, &body, false));
        }
        self.bus.emit(Event::Repos(ids));
        self.recompute_status();
    }

    /// Après une mise à jour : les inputs `names` (tous si vide) ne sont plus en attente.
    pub fn record_update(&self, repo: &Path, names: &[String]) {
        let key = canon(repo);
        {
            let mut cache = lock(&self.cache);
            if let Some(e) = cache.entries.get_mut(&key) {
                if let Some(p) = e.pending.as_mut() {
                    if names.is_empty() {
                        p.clear();
                    } else {
                        p.retain(|c| !names.contains(&c.name));
                    }
                }
            }
            if let Some(k) = cache.known.as_mut().and_then(|k| k.get_mut(&key)) {
                k.retain(|c| !names.is_empty() && !names.contains(&c.name));
            }
        }
        self.bus
            .emit(Event::Repos(vec![nixos_flakes_core::status::repo_id(&key)]));
        self.recompute_status();
    }

    /// Entrée du cache d'un dépôt.
    pub fn repo_entry(&self, repo: &Path) -> RepoEntry {
        lock(&self.cache)
            .entries
            .get(&canon(repo))
            .cloned()
            .unwrap_or_default()
    }
}

/// Dépôts dont des mises à jour sont nouvelles depuis `known` (nom court, nombre).
pub fn new_updates(known: &Pending, fresh: &Pending) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = fresh
        .iter()
        .filter(|(repo, changes)| {
            notify::has_new_updates(known.get(*repo).map(Vec::as_slice), changes)
        })
        .map(|(repo, changes)| (repo_name(repo), changes.len()))
        .collect();
    out.sort();
    out
}

/// Nom court d'un dépôt (dernier composant du chemin).
pub fn repo_name(repo: &Path) -> String {
    repo.file_name().map_or_else(
        || repo.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn change(name: &str, rev: &str) -> InputChange {
        InputChange {
            name: name.into(),
            old_rev: None,
            new_rev: Some(rev.into()),
            old_date: None,
            new_date: None,
        }
    }

    #[test]
    fn only_unseen_updates_are_notified() {
        let repo = PathBuf::from("/srv/nixos");
        let mut known = Pending::new();
        let mut fresh = Pending::new();
        fresh.insert(repo.clone(), vec![change("nixpkgs", "1")]);
        assert_eq!(new_updates(&known, &fresh), [("nixos".to_string(), 1)]);
        known.insert(repo.clone(), vec![change("nixpkgs", "1")]);
        assert!(new_updates(&known, &fresh).is_empty());
        fresh.insert(repo, vec![change("nixpkgs", "2")]);
        assert_eq!(new_updates(&known, &fresh).len(), 1);
    }

    #[test]
    fn config_cache_reloads_only_when_mtime_changes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "check_interval_minutes = 7\n").unwrap();
        let mut cache = ConfigCache::new(p.clone());
        assert_eq!(cache.get().unwrap().check_interval_minutes, 7);
        let m = mtime(&p).unwrap();
        std::fs::write(&p, "scan_depth = [").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(m)
            .unwrap();
        assert_eq!(cache.get().unwrap().check_interval_minutes, 7);
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(m + std::time::Duration::from_secs(5))
            .unwrap();
        assert!(cache.get().is_err());
        assert!(cache.get().is_err());
    }

    #[test]
    fn poisoned_mutex_is_recovered() {
        let m = Arc::new(Mutex::new(DaemonStatus::default()));
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("empoisonne");
        })
        .join();
        assert!(m.is_poisoned());
        assert_eq!(lock(&m).to_json(), DaemonStatus::default().to_json());
    }
}
