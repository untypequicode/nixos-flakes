//! Requêtes D-Bus de diagnostic (`doctor`). Le démon n'expose plus d'interface D-Bus : il
//! réclame seulement son nom de bus (instance unique) et héberge l'icône d'état ; la CLI lui
//! parle par HTTP (voir `client`).

use std::time::Duration;

/// Nom de bus du StatusNotifierWatcher (zone de notification).
const SNI_WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// Vrai si `name` a un propriétaire sur le bus de session.
fn name_has_owner(name: &'static str) -> Result<bool, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("runtime : {e}"))?;
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(3), async {
            let connection = zbus::Connection::session()
                .await
                .map_err(|e| format!("bus de session indisponible : {e}"))?;
            let proxy = zbus::fdo::DBusProxy::new(&connection)
                .await
                .map_err(|e| format!("D-Bus : {e}"))?;
            let name = zbus::names::BusName::try_from(name).map_err(|e| e.to_string())?;
            proxy
                .name_has_owner(name)
                .await
                .map_err(|e| format!("D-Bus : {e}"))
        })
        .await
        .unwrap_or_else(|_| Err("délai dépassé en interrogeant le bus".to_string()))
    })
}

/// Vrai si une zone de notification (StatusNotifierWatcher) est présente sur le bus de session.
pub fn sni_watcher_present() -> Result<bool, String> {
    name_has_owner(SNI_WATCHER)
}

/// Vrai si le démon détient son nom de bus (il tourne, même si son serveur HTTP est arrêté).
pub fn daemon_running() -> Result<bool, String> {
    name_has_owner(nixos_flakes_core::daemon::BUS_NAME)
}
