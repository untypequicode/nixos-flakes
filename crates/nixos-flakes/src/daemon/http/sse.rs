//! Flux d'événements `GET /api/events` (Server-Sent Events).
//!
//! À la connexion : un événement `status` (état courant). Ensuite : `status`, `repos`, `job`,
//! `log`, `generations`, et `resync` si le client a pris trop de retard (il doit alors tout
//! relire). Commentaire `: ping` toutes les 15 s. `Last-Event-ID` n'est pas rejoué : le client
//! relit l'état par l'API REST à chaque (re)connexion.

use crate::daemon::app::App;
use axum::extract::State;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use futures_util::stream::Stream;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

/// Intervalle du commentaire de maintien de connexion.
pub const HEARTBEAT: Duration = Duration::from_secs(15);

/// `GET /api/events`.
pub async fn events(
    State(app): State<Arc<App>>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = app.bus.subscribe();
    let initial = SseEvent::default()
        .event("status")
        .data(serde_json::to_string(&app.status()).unwrap_or_default());
    let stream = futures_util::stream::unfold((rx, Some(initial)), |(mut rx, init)| async move {
        if let Some(e) = init {
            return Some((Ok(e), (rx, None)));
        }
        match rx.recv().await {
            Ok(n) => {
                let e = SseEvent::default()
                    .id(n.id.to_string())
                    .event(n.event.name())
                    .data(n.event.data());
                Some((Ok(e), (rx, None)))
            }
            Err(RecvError::Lagged(_)) => Some((
                Ok(SseEvent::default().event("resync").data("{}")),
                (rx, None),
            )),
            Err(RecvError::Closed) => None,
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(HEARTBEAT).text("ping"))
}
