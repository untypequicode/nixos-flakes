//! Événements diffusés aux clients du tableau de bord (flux SSE `GET /api/events`).

use nixos_flakes_core::daemon::DaemonStatus;
use nixos_flakes_core::jobs::JobSnapshot;
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::broadcast;

/// Capacité du canal : un client trop lent reçoit `resync` et doit tout relire.
const CAPACITY: usize = 1024;

/// Événement du démon.
#[derive(Debug, Clone)]
pub enum Event {
    /// État global changé (données : `DaemonStatus`).
    Status(DaemonStatus),
    /// Dépôts à relire (identifiants ; vide = tous).
    Repos(Vec<String>),
    /// Instantané d'un job (création, changement d'état ou de progression).
    Job(Box<JobSnapshot>),
    /// Nouvelles lignes de journal d'un job (`start` : numéro de la première).
    Log {
        job: String,
        start: u64,
        lines: Vec<String>,
    },
    /// Générations du système changées.
    Generations,
}

impl Event {
    /// Nom SSE (`event:`).
    pub fn name(&self) -> &'static str {
        match self {
            Event::Status(_) => "status",
            Event::Repos(_) => "repos",
            Event::Job(_) => "job",
            Event::Log { .. } => "log",
            Event::Generations => "generations",
        }
    }

    /// Données JSON (`data:`).
    pub fn data(&self) -> String {
        let v = match self {
            Event::Status(s) => serde_json::to_value(s).unwrap_or_default(),
            Event::Repos(ids) => json!({ "ids": ids }),
            Event::Job(j) => serde_json::to_value(j.as_ref()).unwrap_or_default(),
            Event::Log { job, start, lines } => {
                json!({ "job": job, "start": start, "lines": lines })
            }
            Event::Generations => json!({}),
        };
        v.to_string()
    }
}

/// Événement numéroté.
#[derive(Debug)]
pub struct Numbered {
    pub id: u64,
    pub event: Event,
}

/// Bus de diffusion (un émetteur, autant d'abonnés que de flux SSE).
pub struct Bus {
    tx: broadcast::Sender<Arc<Numbered>>,
    seq: AtomicU64,
}

impl Default for Bus {
    fn default() -> Self {
        Bus {
            tx: broadcast::channel(CAPACITY).0,
            seq: AtomicU64::new(1),
        }
    }
}

impl Bus {
    /// Diffuse `event` (sans effet s'il n'y a aucun abonné).
    pub fn emit(&self, event: Event) {
        let id = self.seq.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(Arc::new(Numbered { id, event }));
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Arc<Numbered>> {
        self.tx.subscribe()
    }
}
