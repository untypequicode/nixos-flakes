//! `nixos-flakes daemon` : processus unique de fond de la session.
//!
//! Il héberge l'icône d'état, possède les opérations longues (jobs), sert le tableau de bord
//! (HTTP sur 127.0.0.1, voir `http`), vérifie périodiquement les mises à jour et surveille le
//! fichier d'état de la mise à niveau automatique. L'instance est unique : il réclame le nom de
//! bus de session et quitte si un autre démon le détient (D-Bus ne sert qu'à cela et à l'icône).

mod app;
mod events;
pub mod http;
mod jobs;
mod runner;
mod tray;

use app::{lock, mtime, App, CheckResult};
use nixos_flakes_core::config::Config;
use nixos_flakes_core::daemon::{self as api, BUS_NAME};
use nixos_flakes_core::jobs::{LogStore, LOG_FILES_KEPT};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Période de surveillance du fichier d'état et des demandes.
const TICK: Duration = Duration::from_secs(5);
/// Rafraîchissement des informations du minuteur et des générations (icône d'état).
const TIMER_REFRESH: Duration = Duration::from_secs(60);
const GENERATIONS_REFRESH: Duration = Duration::from_secs(300);

/// Durée maximale d'un cycle de vérification (tous dépôts), en plus des délais propres
/// à chaque commande : une vérification bloquée ne fige jamais la boucle.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// Drapeau « vérification en cours » : libéré à la fin RÉELLE de la tâche bloquante (même après
/// un délai dépassé côté boucle, la tâche continue). Tant qu'il est levé, on saute le cycle
/// au lieu d'empiler des vérifications.
struct BusyGuard(Arc<AtomicBool>);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Délais de relance de l'icône : doublent à chaque échec, de 5 s à 5 min.
const TRAY_BACKOFF_MIN: Duration = Duration::from_secs(5);
const TRAY_BACKOFF_MAX: Duration = Duration::from_secs(300);

/// Intervalle de vérification périodique (`None` = désactivé).
fn check_interval(config: &Result<Config, String>) -> Option<Duration> {
    let minutes = config.as_ref().map_or(60, |c| c.check_interval_minutes);
    (minutes > 0).then(|| Duration::from_secs(u64::from(minutes) * 60))
}

/// Ouvre une page du tableau de bord dans le navigateur (lien à code unique).
pub fn open_page(app: &App, page: &str) -> Result<(), String> {
    let d = lock(&app.dashboard).clone();
    let (Some(url), Some(sec)) = (d.url, d.security) else {
        return Err(d
            .error
            .unwrap_or_else(|| "le serveur du tableau de bord n'est pas démarré".into()));
    };
    let code = sec.mint_code().map_err(|e| e.to_string())?;
    let browser = app.config().ok().and_then(|c| c.browser_command);
    crate::open::launch_browser(
        &crate::open::auth_url(&url, &code, page),
        browser.as_deref(),
    )
    .map(|_| ())
}

/// Suspend (`stop`) ou reprend (`start`) le minuteur de la mise à niveau automatique jusqu'à la
/// prochaine session (non persistant), puis relit son état (bloquant). Partagé par l'icône
/// d'état et `POST /api/auto-upgrade`.
pub fn set_timer_active(app: &App, active: bool) -> Result<(), String> {
    let verb = if active { "start" } else { "stop" };
    let res = std::process::Command::new("systemctl")
        .args(["--user", verb, tray::TIMER_UNIT])
        .stdin(std::process::Stdio::null())
        .output();
    refresh_timer(app);
    match res {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "systemctl --user {verb} {} a échoué : {}",
            tray::TIMER_UNIT,
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("systemctl introuvable : {e}")),
    }
}

/// Relit l'état du minuteur de la mise à niveau automatique (bloquant).
pub fn refresh_timer(app: &App) {
    let out = std::process::Command::new("systemctl")
        .args([
            "--user",
            "show",
            tray::TIMER_UNIT,
            "-p",
            "LoadState",
            "-p",
            "ActiveState",
            "-p",
            "NextElapseUSecRealtime",
            "--timestamp=unix",
        ])
        .stdin(std::process::Stdio::null())
        .output();
    let info = match out {
        Ok(o) if o.status.success() => tray::parse_timer(&String::from_utf8_lossy(&o.stdout)),
        _ => app::TimerInfo::default(),
    };
    let changed = {
        let mut cur = lock(&app.timer);
        let changed = *cur != info;
        *cur = info;
        changed
    };
    if changed {
        app.tray_refresh.notify_one();
    }
}

/// Point d'entrée : bloque jusqu'à SIGTERM/SIGINT. `config_path` : fichier de configuration
/// (option globale `--config`).
pub fn run(config_path: PathBuf) -> Result<ExitCode, String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime : {e}"))?;
    let res = runtime.block_on(serve(config_path));
    // Sans attendre les tâches bloquantes restantes (notification qui attend un clic…).
    runtime.shutdown_timeout(Duration::from_secs(2));
    res
}

/// Icône d'état avec relance temporisée (échec du démarrage ou chute de l'hôte).
struct TrayKeeper {
    app: Arc<App>,
    handle: Option<ksni::Handle<tray::StatusTray>>,
    delay: Duration,
    next_try: Instant,
}

impl TrayKeeper {
    fn new(app: Arc<App>) -> Self {
        TrayKeeper {
            app,
            handle: None,
            delay: TRAY_BACKOFF_MIN,
            next_try: Instant::now(),
        }
    }

    /// Relance l'icône si elle est absente ou fermée et que le délai est écoulé.
    async fn ensure(&mut self) {
        if self.handle.as_ref().is_some_and(|h| !h.is_closed()) {
            return;
        }
        if self.handle.take().is_some() {
            eprintln!("l'icône d'état s'est arrêtée ; nouvelle tentative.");
        }
        if Instant::now() < self.next_try {
            return;
        }
        use ksni::TrayMethods;
        let tray = tray::StatusTray {
            model: tray::TrayModel::from_app(&self.app),
            app: self.app.clone(),
            rt: tokio::runtime::Handle::current(),
        };
        // Sans hôte StatusNotifier, l'icône apparaîtra dès qu'il sera là.
        match tray.assume_sni_available(true).spawn().await {
            Ok(h) => {
                self.handle = Some(h);
                self.delay = TRAY_BACKOFF_MIN;
            }
            Err(e) => {
                eprintln!(
                    "icône d'état indisponible : {e} (nouvelle tentative dans {} s)",
                    self.delay.as_secs()
                );
                self.next_try = Instant::now() + self.delay;
                self.delay = (self.delay * 2).min(TRAY_BACKOFF_MAX);
            }
        }
    }

    /// Met l'icône à jour avec l'état courant du démon.
    async fn refresh(&self) {
        if let Some(h) = &self.handle {
            let model = tray::TrayModel::from_app(&self.app);
            h.update(|t| t.model = model).await;
        }
    }
}

/// Attend SIGTERM ou SIGINT.
async fn shutdown_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let (Ok(mut term), Ok(mut int)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        eprintln!("signaux d'arrêt indisponibles : arrêt propre désactivé.");
        std::future::pending::<()>().await;
        return;
    };
    tokio::select! {
        _ = term.recv() => {}
        _ = int.recv() => {}
    }
}

/// Réclame le nom de bus de session sans file d'attente ; `Ok(None)` : un autre démon le tient.
async fn claim_bus_name() -> Result<Option<zbus::Connection>, String> {
    let connection = zbus::connection::Builder::session()
        .map_err(|e| format!("D-Bus : {e}"))?
        .build()
        .await
        .map_err(|e| format!("D-Bus : {e}"))?;
    // `Builder::name` met en file d'attente au lieu d'échouer : on réclame le nom sans file
    // d'attente pour garantir l'instance unique.
    let reply = zbus::fdo::DBusProxy::new(&connection)
        .await
        .map_err(|e| format!("D-Bus : {e}"))?
        .request_name(
            BUS_NAME.try_into().map_err(|e| format!("D-Bus : {e}"))?,
            zbus::fdo::RequestNameFlags::DoNotQueue.into(),
        )
        .await
        .map_err(|e| format!("D-Bus : {e}"))?;
    Ok(matches!(
        reply,
        zbus::fdo::RequestNameReply::PrimaryOwner | zbus::fdo::RequestNameReply::AlreadyOwner
    )
    .then_some(connection))
}

/// Vérification complète des dépôts surveillés (périodique, forcée ou après une mise à niveau).
async fn periodic_check(app: Arc<App>, cfg: Result<Config, String>, guard: BusyGuard) {
    let outcome = tokio::time::timeout(
        CHECK_TIMEOUT,
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            runner::check_all(&cfg)
        }),
    )
    .await;
    let (results, config_error): (Vec<CheckResult>, Option<String>) = match outcome {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => (Vec::new(), Some(format!("vérification interrompue : {e}"))),
        Err(_) => (
            Vec::new(),
            Some(format!(
                "vérification interrompue : délai de {} min dépassé",
                CHECK_TIMEOUT.as_secs() / 60
            )),
        ),
    };
    if let Some(e) = &config_error {
        eprintln!("{e}");
    }
    lock(&app.cache).checking = false;
    app.record_check(results, true, config_error);
}

async fn serve(config_path: PathBuf) -> Result<ExitCode, String> {
    let Some(_bus) = claim_bus_name().await? else {
        eprintln!("le démon nixos-flakes est déjà lancé.");
        return Ok(ExitCode::SUCCESS);
    };

    let store = LogStore::default_dir().map(|d| LogStore::new(d, LOG_FILES_KEPT));
    let app = App::new(config_path, Arc::new(runner::RealRunner), store, true);
    let status_path = api::status_file_path();
    app.set_upgrade_record(status_path.as_deref().and_then(api::read_upgrade_record));
    {
        let a = app.clone();
        tokio::task::spawn_blocking(move || {
            a.refresh_generations();
            refresh_timer(&a);
        });
    }
    let server = http::start(app.clone()).await;
    tokio::spawn(jobs::flush_loop(app.clone()));

    let mut tray = TrayKeeper::new(app.clone());
    tray.ensure().await;

    let mut last_file = status_path.as_deref().and_then(mtime);
    let mut last_check: Option<Instant> = None;
    let mut last_timer = Instant::now();
    let mut last_gens = Instant::now();
    let check_busy = Arc::new(AtomicBool::new(false));
    let mut tick = tokio::time::interval(TICK);
    let stop = shutdown_signal();
    tokio::pin!(stop);

    loop {
        tokio::select! {
            _ = tick.tick() => {}
            () = app.tray_refresh.notified() => {
                tray.refresh().await;
                continue;
            }
            () = &mut stop => break,
        }
        tray.ensure().await;
        if last_timer.elapsed() >= TIMER_REFRESH {
            last_timer = Instant::now();
            let a = app.clone();
            tokio::task::spawn_blocking(move || refresh_timer(&a));
        }
        if last_gens.elapsed() >= GENERATIONS_REFRESH {
            last_gens = Instant::now();
            let a = app.clone();
            tokio::task::spawn_blocking(move || a.refresh_generations());
        }
        let file = status_path.as_deref().and_then(mtime);
        let file_changed = file != last_file;
        last_file = file;
        if file_changed {
            app.set_upgrade_record(status_path.as_deref().and_then(api::read_upgrade_record));
        }
        let cfg = app.config();
        let due = match (last_check, check_interval(&cfg)) {
            (None, _) => true,
            (Some(t), Some(every)) => t.elapsed() >= every,
            (Some(_), None) => false,
        };
        if !(file_changed || due) {
            continue;
        }
        // Une vérification précédente encore en cours (bloquée au-delà de CHECK_TIMEOUT) : on
        // saute le cycle plutôt que d'en empiler une autre.
        if check_busy.load(Ordering::Acquire) {
            eprintln!("vérification précédente encore en cours : cycle ignoré.");
            continue;
        }
        app.set_checking(true);
        check_busy.store(true, Ordering::Release);
        last_check = Some(Instant::now());
        // La vérification tourne à part : la boucle continue de servir l'icône pendant ce temps.
        tokio::spawn(periodic_check(
            app.clone(),
            cfg,
            BusyGuard(check_busy.clone()),
        ));
    }

    eprintln!("arrêt demandé : fermeture du démon.");
    if let Some(handle) = tray.handle.take() {
        handle.shutdown().await;
    }
    if let Some(s) = server {
        s.stop().await;
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_interval_follows_config() {
        let cfg = Config {
            check_interval_minutes: 0,
            ..Config::default()
        };
        assert_eq!(check_interval(&Ok(cfg)), None);
        assert_eq!(
            check_interval(&Err("x".into())),
            Some(Duration::from_secs(3600))
        );
    }
}
