//! Opérations longues (jobs) possédées par le démon : description ([`JobSpec`]), état
//! ([`JobState`], [`JobSnapshot`]), journal borné en mémoire ([`LogRing`]) et journaux complets sur
//! disque ([`LogStore`]). L'exécution elle-même (asynchrone, file d'attente) est dans le démon ;
//! ce module est synchrone et partagé avec la CLI, qui délègue ses opérations au démon.
//! Voir `docs/ARCHITECTURE.md` (« Jobs »).

use crate::error::{Error, Result};
use crate::helper::{CleanPolicy, Mode, Verb, DAYS_RANGE, KEEP_RANGE};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Lignes gardées en mémoire par job.
pub const LOG_RING_LINES: usize = 2000;
/// Journaux complets gardés sur disque.
pub const LOG_FILES_KEPT: usize = 50;

/// Description d'un job. JSON : objet à étiquette `kind` (`{"kind":"apply","mode":"boot"}`).
/// `repo` absent = dépôt système. Dans l'API HTTP, `repo` est l'identifiant du dépôt ; le
/// démon le remplace par son chemin avant de construire ce type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum JobSpec {
    /// Vérification des mises à jour (simulation) ; sans `repo` : dépôt système et dépôts suivis.
    Check {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
    },
    /// Mise à jour (`nix flake update`), de tous les inputs ou de `inputs` ; `commit` valide
    /// `flake.lock` si des inputs ont changé.
    Update {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        #[serde(default)]
        inputs: Vec<String>,
        #[serde(default)]
        commit: bool,
    },
    /// Commit : `flake.lock` seul (défaut) ou tout l'arbre (`all`) ; message par défaut pour le
    /// verrou seul.
    Commit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default)]
        all: bool,
    },
    /// `git push`.
    Push {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
    },
    /// `git fetch` seul (met à jour l'avance/le retard).
    Fetch {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
    },
    /// Synchroniser : `git fetch` puis `pull --ff-only`.
    Sync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
    },
    /// Application du dépôt système (assistant privilégié).
    Apply {
        #[serde(default)]
        mode: Mode,
    },
    /// Mise à niveau : mise à jour du dépôt système puis application.
    Upgrade {},
    /// Retour à la génération précédente.
    Rollback {},
    /// Activation de la génération `generation`.
    SwitchTo { generation: u32 },
    /// Nettoyage : exactement un de `keep` (1-100) ou `older_than_days` (1-3650).
    Clean {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        older_than_days: Option<u32>,
    },
    /// Déclare `name` dans l'Emplacement `location` du Fichier de config `file` (relatif au dépôt).
    PkgAdd {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        name: String,
        file: PathBuf,
        location: String,
    },
    /// Retire `name` de l'Emplacement.
    PkgRemove {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        name: String,
        file: PathBuf,
        location: String,
    },
    /// Déplace `name` d'un Emplacement à un autre.
    PkgMove {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repo: Option<PathBuf>,
        name: String,
        from_file: PathBuf,
        from_location: String,
        to_file: PathBuf,
        to_location: String,
    },
}

impl JobSpec {
    /// Clé `kind` (JSON).
    pub fn kind(&self) -> &'static str {
        match self {
            JobSpec::Check { .. } => "check",
            JobSpec::Update { .. } => "update",
            JobSpec::Commit { .. } => "commit",
            JobSpec::Push { .. } => "push",
            JobSpec::Fetch { .. } => "fetch",
            JobSpec::Sync { .. } => "sync",
            JobSpec::Apply { .. } => "apply",
            JobSpec::Upgrade {} => "upgrade",
            JobSpec::Rollback {} => "rollback",
            JobSpec::SwitchTo { .. } => "switch_to",
            JobSpec::Clean { .. } => "clean",
            JobSpec::PkgAdd { .. } => "pkg_add",
            JobSpec::PkgRemove { .. } => "pkg_remove",
            JobSpec::PkgMove { .. } => "pkg_move",
        }
    }

    /// Dépôt explicitement désigné (`None` : dépôt système, ou aucun dépôt).
    pub fn repo(&self) -> Option<&Path> {
        match self {
            JobSpec::Check { repo }
            | JobSpec::Update { repo, .. }
            | JobSpec::Commit { repo, .. }
            | JobSpec::Push { repo }
            | JobSpec::Fetch { repo }
            | JobSpec::Sync { repo }
            | JobSpec::PkgAdd { repo, .. }
            | JobSpec::PkgRemove { repo, .. }
            | JobSpec::PkgMove { repo, .. } => repo.as_deref(),
            _ => None,
        }
    }

    /// Remplace le dépôt (pour les variantes qui en ont un).
    pub fn set_repo(&mut self, path: PathBuf) {
        match self {
            JobSpec::Check { repo }
            | JobSpec::Update { repo, .. }
            | JobSpec::Commit { repo, .. }
            | JobSpec::Push { repo }
            | JobSpec::Fetch { repo }
            | JobSpec::Sync { repo }
            | JobSpec::PkgAdd { repo, .. }
            | JobSpec::PkgRemove { repo, .. }
            | JobSpec::PkgMove { repo, .. } => *repo = Some(path),
            _ => {}
        }
    }

    /// Vrai si la variante accepte un dépôt.
    pub fn takes_repo(&self) -> bool {
        !matches!(
            self,
            JobSpec::Apply { .. }
                | JobSpec::Upgrade {}
                | JobSpec::Rollback {}
                | JobSpec::SwitchTo { .. }
                | JobSpec::Clean { .. }
        )
    }

    /// Opération qui passe par l'assistant privilégié (sérialisées entre elles).
    pub fn is_privileged(&self) -> bool {
        !self.takes_repo()
    }

    /// Opération qui agit sur le dépôt système de la machine (celui de l'assistant privilégié).
    pub fn uses_system_target(&self) -> bool {
        matches!(self, JobSpec::Apply { .. } | JobSpec::Upgrade {})
    }

    /// Annulation possible sans risque : commandes en utilisateur qu'on peut tuer, et
    /// construction de l'assistant privilégié.
    pub fn is_cancellable(&self) -> bool {
        matches!(
            self,
            JobSpec::Check { .. }
                | JobSpec::Update { .. }
                | JobSpec::Fetch { .. }
                | JobSpec::Sync { .. }
                | JobSpec::Push { .. }
                | JobSpec::Apply { .. }
                | JobSpec::Upgrade {}
        )
    }

    /// Verbe de l'assistant privilégié, pour les opérations qui n'utilisent que lui.
    pub fn helper_verb(&self) -> Option<Verb> {
        match self {
            JobSpec::Apply { mode } => Some(Verb::Apply(*mode)),
            JobSpec::Rollback {} => Some(Verb::Rollback),
            JobSpec::SwitchTo { generation } => Some(Verb::SwitchTo(*generation)),
            JobSpec::Clean { .. } => self.clean_policy().ok().map(Verb::Clean),
            _ => None,
        }
    }

    /// Politique de `clean` (exactement un critère, dans les bornes).
    pub fn clean_policy(&self) -> std::result::Result<CleanPolicy, String> {
        let JobSpec::Clean {
            keep,
            older_than_days,
        } = self
        else {
            return Err("pas un nettoyage".into());
        };
        let in_range = |v: u32, r: (u32, u32)| (r.0..=r.1).contains(&v);
        match (keep, older_than_days) {
            (Some(n), None) if in_range(*n, KEEP_RANGE) => Ok(CleanPolicy::Keep(*n)),
            (None, Some(d)) if in_range(*d, DAYS_RANGE) => Ok(CleanPolicy::OlderThan(*d)),
            (Some(_), None) => Err(format!(
                "keep doit être compris entre {} et {}",
                KEEP_RANGE.0, KEEP_RANGE.1
            )),
            (None, Some(_)) => Err(format!(
                "older_than_days doit être compris entre {} et {}",
                DAYS_RANGE.0, DAYS_RANGE.1
            )),
            _ => Err("indiquez exactement un critère : keep ou older_than_days".into()),
        }
    }

    /// Contrôles indépendants de la machine ; message d'erreur en français.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let name_ok = |n: &str| !n.trim().is_empty() && !n.starts_with('-');
        match self {
            JobSpec::SwitchTo { generation: 0 } => {
                Err("generation doit être un numéro supérieur ou égal à 1".into())
            }
            JobSpec::Clean { .. } => self.clean_policy().map(|_| ()),
            JobSpec::Update { inputs, .. } if inputs.iter().any(|i| !name_ok(i)) => {
                Err("nom d'input invalide".into())
            }
            JobSpec::Commit {
                message, all: true, ..
            } if message.as_deref().is_none_or(|m| m.trim().is_empty()) => {
                Err("un message est obligatoire pour valider tout l'arbre (all)".into())
            }
            JobSpec::PkgAdd { name, location, .. } | JobSpec::PkgRemove { name, location, .. }
                if !name_ok(name) || location.is_empty() =>
            {
                Err("name et location sont obligatoires".into())
            }
            JobSpec::PkgMove {
                name,
                from_location,
                to_location,
                ..
            } if !name_ok(name) || from_location.is_empty() || to_location.is_empty() => {
                Err("name, from_location et to_location sont obligatoires".into())
            }
            _ => Ok(()),
        }
    }

    /// Libellé français.
    pub fn label(&self) -> String {
        match self {
            JobSpec::Check { .. } => "Vérification des mises à jour".into(),
            JobSpec::Update { inputs, .. } if inputs.is_empty() => "Mise à jour".into(),
            JobSpec::Update { inputs, .. } => format!("Mise à jour de {}", inputs.join(", ")),
            JobSpec::Commit { all: false, .. } => "Commit de flake.lock".into(),
            JobSpec::Commit { all: true, .. } => "Commit".into(),
            JobSpec::Push { .. } => "Envoi (git push)".into(),
            JobSpec::Fetch { .. } => "Récupération (git fetch)".into(),
            JobSpec::Sync { .. } => "Synchronisation".into(),
            JobSpec::Apply { mode } => format!("Application ({})", mode.as_str()),
            JobSpec::Upgrade {} => "Mise à niveau".into(),
            JobSpec::Rollback {} => "Retour à la génération précédente".into(),
            JobSpec::SwitchTo { generation } => format!("Activation de la génération {generation}"),
            JobSpec::Clean { .. } => "Nettoyage".into(),
            JobSpec::PkgAdd { name, .. } => format!("Ajout du paquet {name}"),
            JobSpec::PkgRemove { name, .. } => format!("Retrait du paquet {name}"),
            JobSpec::PkgMove { name, .. } => format!("Déplacement du paquet {name}"),
        }
    }
}

/// État d'un job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    /// L'activation a échoué et l'assistant a réactivé la génération précédente.
    RolledBack,
}

impl JobState {
    /// Vrai si le job est terminé.
    pub fn is_final(self) -> bool {
        !matches!(self, JobState::Queued | JobState::Running)
    }
}

/// Avancement d'un job.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Étape en cours (libellé français, ex. « Construction de la configuration… »).
    pub phase: Option<String>,
    /// 0 à 100, quand il est connu (construction nix).
    pub percent: Option<u8>,
    /// Détail : « 3/4 constructions · 5/5 téléchargements ».
    pub detail: Option<String>,
    /// Dérivation en cours de construction.
    pub current: Option<String>,
}

/// Issue d'un job, renvoyée par l'exécutant.
#[derive(Debug, Clone, PartialEq)]
pub enum Finish {
    Succeeded {
        summary: String,
        data: serde_json::Value,
    },
    RolledBack {
        error: String,
        data: serde_json::Value,
    },
    Failed {
        error: String,
        piste: Option<String>,
    },
    Cancelled,
}

impl Finish {
    /// État final correspondant.
    pub fn state(&self) -> JobState {
        match self {
            Finish::Succeeded { .. } => JobState::Succeeded,
            Finish::RolledBack { .. } => JobState::RolledBack,
            Finish::Failed { .. } => JobState::Failed,
            Finish::Cancelled => JobState::Cancelled,
        }
    }

    /// Échec à partir d'une erreur de la bibliothèque (annulation reconnue).
    pub fn from_error(e: &Error) -> Self {
        match e {
            Error::Cancelled => Finish::Cancelled,
            Error::RepoBusy => Finish::Failed {
                error: e.to_string(),
                piste: Some(
                    "attendez la fin de l'opération en cours (CLI, minuteur ou autre job), puis relancez."
                        .into(),
                ),
            },
            _ => Finish::Failed {
                error: e.to_string(),
                piste: None,
            },
        }
    }
}

/// Instantané d'un job (JSON de l'API).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobSnapshot {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub spec: JobSpec,
    /// Chemin du dépôt concerné (résolu ; dépôt système pour les opérations privilégiées).
    pub repo: Option<String>,
    pub repo_id: Option<String>,
    pub state: JobState,
    /// Qui l'a lancé : `dashboard`, `cli`, `tray`.
    pub origin: String,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub progress: Progress,
    pub cancellable: bool,
    pub cancel_requested: bool,
    /// Résumé du succès.
    pub summary: Option<String>,
    pub error: Option<String>,
    pub piste: Option<String>,
    /// Données propres au type de job (voir `docs/ARCHITECTURE.md`).
    pub result: Option<serde_json::Value>,
    /// Nombre total de lignes de journal émises.
    pub log_lines: u64,
}

/// Journal borné en mémoire ; chaque ligne a un numéro croissant (à partir de 0).
#[derive(Debug, Clone)]
pub struct LogRing {
    cap: usize,
    start: u64,
    lines: VecDeque<String>,
}

impl Default for LogRing {
    fn default() -> Self {
        LogRing::new(LOG_RING_LINES)
    }
}

impl LogRing {
    pub fn new(cap: usize) -> Self {
        LogRing {
            cap: cap.max(1),
            start: 0,
            lines: VecDeque::new(),
        }
    }

    /// Ajoute une ligne (la plus ancienne est oubliée au-delà de la capacité).
    pub fn push(&mut self, line: String) {
        if self.lines.len() == self.cap {
            self.lines.pop_front();
            self.start += 1;
        }
        self.lines.push_back(line);
    }

    /// Numéro de la prochaine ligne (= nombre total de lignes reçues).
    pub fn next_seq(&self) -> u64 {
        self.start + self.lines.len() as u64
    }

    /// Lignes de numéro `>= since` encore en mémoire : (numéro de la première, lignes).
    pub fn since(&self, since: u64) -> (u64, Vec<String>) {
        let first = since.max(self.start);
        let skip = usize::try_from(first - self.start).unwrap_or(usize::MAX);
        (first, self.lines.iter().skip(skip).cloned().collect())
    }
}

/// Identifiant de job : `<horodatage>-<compteur>` (sûr pour une URL et un nom de fichier).
pub fn new_id(now: i64, counter: u64) -> String {
    format!("{now}-{counter}")
}

/// Vrai si `id` a la forme d'un identifiant de job.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// Journaux complets : un fichier `<id>.log` par job, les plus récents gardés.
#[derive(Debug, Clone)]
pub struct LogStore {
    dir: PathBuf,
    keep: usize,
}

impl LogStore {
    /// `$XDG_STATE_HOME/nixos-flakes/jobs` (repli `~/.local/state`) ; `None` sans ces variables.
    pub fn default_dir() -> Option<PathBuf> {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
        let base = var("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
        Some(base.join("nixos-flakes").join("jobs"))
    }

    pub fn new(dir: PathBuf, keep: usize) -> Self {
        LogStore { dir, keep }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Chemin du journal de `id` (refusé si l'identifiant est invalide).
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join(format!("{id}.log")))
    }

    /// Crée le journal de `id` (dossier 0700, fichier 0600) puis supprime les plus anciens.
    pub fn create(&self, id: &str) -> Result<std::fs::File> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let path = self
            .path(id)
            .ok_or_else(|| Error::Config(format!("identifiant de job invalide : {id}")))?;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(|e| Error::io(&self.dir, e))?;
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| Error::io(&path, e))?;
        self.prune();
        Ok(f)
    }

    /// Garde les `keep` journaux les plus récents (ordre des identifiants numériques).
    pub fn prune(&self) {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut logs: Vec<((i64, u64), PathBuf)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let id = name.strip_suffix(".log")?;
                let (t, n) = id.split_once('-')?;
                Some(((t.parse().ok()?, n.parse().ok()?), e.path()))
            })
            .collect();
        logs.sort();
        let excess = logs.len().saturating_sub(self.keep);
        for (_, p) in logs.into_iter().take(excess) {
            let _ = std::fs::remove_file(p);
        }
    }

    /// Contenu complet du journal de `id`.
    pub fn read(&self, id: &str) -> Option<String> {
        std::fs::read_to_string(self.path(id)?).ok()
    }
}

/// Écrit des lignes dans un journal ouvert (erreurs ignorées : le journal est accessoire).
pub fn append_lines(file: &mut std::fs::File, lines: &[String]) {
    let mut buf = String::new();
    for l in lines {
        buf.push_str(l);
        buf.push('\n');
    }
    let _ = file.write_all(buf.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn spec(v: serde_json::Value) -> std::result::Result<JobSpec, serde_json::Error> {
        serde_json::from_value(v)
    }

    #[test]
    fn spec_json_shapes() {
        assert_eq!(
            spec(json!({"kind":"apply"})).unwrap(),
            JobSpec::Apply { mode: Mode::Switch }
        );
        assert_eq!(
            spec(json!({"kind":"apply","mode":"boot"})).unwrap(),
            JobSpec::Apply { mode: Mode::Boot }
        );
        assert_eq!(
            spec(json!({"kind":"upgrade"})).unwrap(),
            JobSpec::Upgrade {}
        );
        assert_eq!(
            spec(json!({"kind":"update","repo":"/r","inputs":["nixpkgs"]})).unwrap(),
            JobSpec::Update {
                repo: Some("/r".into()),
                inputs: vec!["nixpkgs".into()],
                commit: false
            }
        );
        assert!(spec(json!({"kind":"apply","mode":"dry-activate"})).is_err());
        assert!(spec(json!({"kind":"frobnicate"})).is_err());
        assert!(spec(json!({"kind":"upgrade","extra":1})).is_err());
        let s = JobSpec::SwitchTo { generation: 4 };
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            json!({"kind":"switch_to","generation":4})
        );
        assert_eq!(s.kind(), "switch_to");
    }

    #[test]
    fn spec_properties_and_validation() {
        let apply = JobSpec::Apply { mode: Mode::Test };
        assert!(apply.is_privileged() && apply.is_cancellable() && apply.uses_system_target());
        assert_eq!(apply.helper_verb(), Some(Verb::Apply(Mode::Test)));
        let rb = JobSpec::Rollback {};
        assert!(rb.is_privileged() && !rb.is_cancellable());
        let mut up = JobSpec::Update {
            repo: None,
            inputs: vec![],
            commit: false,
        };
        assert!(!up.is_privileged() && up.takes_repo());
        up.set_repo("/x".into());
        assert_eq!(up.repo(), Some(Path::new("/x")));
        assert!(JobSpec::SwitchTo { generation: 0 }.validate().is_err());
        let clean = |k, d| JobSpec::Clean {
            keep: k,
            older_than_days: d,
        };
        assert!(clean(Some(5), None).validate().is_ok());
        assert_eq!(
            clean(None, Some(30)).helper_verb(),
            Some(Verb::Clean(CleanPolicy::OlderThan(30)))
        );
        assert!(clean(None, None).validate().is_err());
        assert!(clean(Some(1), Some(1)).validate().is_err());
        assert!(clean(Some(101), None).validate().is_err());
        assert!(JobSpec::Commit {
            repo: None,
            message: None,
            all: true
        }
        .validate()
        .is_err());
        assert!(JobSpec::Update {
            repo: None,
            inputs: vec!["--option".into()],
            commit: false
        }
        .validate()
        .is_err());
        assert_eq!(rb.label(), "Retour à la génération précédente");
    }

    #[test]
    fn finish_from_errors() {
        assert_eq!(Finish::from_error(&Error::Cancelled), Finish::Cancelled);
        assert!(matches!(
            Finish::from_error(&Error::RepoBusy),
            Finish::Failed { piste: Some(_), .. }
        ));
        assert_eq!(Finish::Cancelled.state(), JobState::Cancelled);
        assert!(JobState::RolledBack.is_final() && !JobState::Queued.is_final());
    }

    #[test]
    fn ring_keeps_last_lines_with_sequence_numbers() {
        let mut r = LogRing::new(3);
        for i in 0..5 {
            r.push(format!("l{i}"));
        }
        assert_eq!(r.next_seq(), 5);
        assert_eq!(r.since(0), (2, vec!["l2".into(), "l3".into(), "l4".into()]));
        assert_eq!(r.since(4), (4, vec!["l4".into()]));
        assert_eq!(r.since(9), (9, vec![]));
    }

    #[test]
    fn log_store_prunes_oldest() {
        let d = tempfile::tempdir().unwrap();
        let store = LogStore::new(d.path().join("jobs"), 3);
        for i in 0..5 {
            let mut f = store.create(&new_id(100, i)).unwrap();
            append_lines(&mut f, &[format!("ligne {i}")]);
        }
        let mut names: Vec<String> = std::fs::read_dir(store.dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["100-2.log", "100-3.log", "100-4.log"]);
        assert_eq!(store.read("100-4").as_deref(), Some("ligne 4\n"));
        assert_eq!(store.path("../etc"), None);
        assert!(!valid_id("1/2"));
    }
}
