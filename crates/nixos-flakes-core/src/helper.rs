//! Assistant privilégié (`nixos-flakes-helper`) : contrat partagé entre l'assistant (root) et
//! le côté utilisateur.
//!
//! - Verbes fermés et analyse stricte de la ligne de commande : [`Verb`], [`parse_args`].
//! - Protocole de sortie : lignes ordinaires et lignes marqueurs préfixées de `\x1e`
//!   ([`Marker`], [`parse_line`]) ; nettoyage des lignes ([`sanitize_line`]).
//! - Résolution du dépôt système par l'assistant, uniquement depuis le fichier de défauts
//!   système ([`resolve_target`]).
//! - Client côté utilisateur : [`run`] lance `pkexec <assistant> <verbe…>` (ou `sudo`, ou
//!   l'assistant directement en root) et traduit les marqueurs en [`Done`].
//!
//! Voir `docs/ARCHITECTURE.md` (« Assistant privilégié ») et `docs/adr/0003-*`.

use crate::error::{Error, Result};
use crate::nix::Privilege;
use serde::Deserialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

/// Préfixe des lignes marqueurs.
pub const MARKER: char = '\x1e';
/// Taille maximale d'une ligne transmise (octets).
pub const MAX_LINE: usize = 4096;
/// Fichier de défauts système écrit par le module NixOS (seule source de l'assistant).
pub const SYSTEM_CONFIG: &str = "/etc/nixos-flakes/config.toml";
/// Dépôt historique, retenu seulement s'il contient `flake.nix`.
pub const LEGACY_REPO: &str = "/etc/nixos";
/// Nom d'hôte du noyau (attribut par défaut).
pub const HOSTNAME_FILE: &str = "/proc/sys/kernel/hostname";
/// Variable posée par l'enveloppe Nix de la CLI : assistant du même paquet.
pub const ENV_HELPER: &str = "NIXOS_FLAKES_HELPER";
/// Action polkit de l'assistant.
pub const POLKIT_ACTION: &str = "io.github.untypequicode.nixos-flakes.helper";
/// Politique polkit installée par le paquet (vue depuis le système).
pub const POLKIT_POLICY: &str =
    "/run/current-system/sw/share/polkit-1/actions/io.github.untypequicode.nixos-flakes.policy";
/// Code de sortie de l'assistant pour un usage incorrect.
pub const EXIT_USAGE: i32 = 2;

// ---------------------------------------------------------------------------
// Verbes
// ---------------------------------------------------------------------------

/// Mode d'activation de `apply`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Switch,
    Boot,
    Test,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Switch => "switch",
            Mode::Boot => "boot",
            Mode::Test => "test",
        }
    }

    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "switch" => Some(Mode::Switch),
            "boot" => Some(Mode::Boot),
            "test" => Some(Mode::Test),
            _ => None,
        }
    }
}

/// Politique de nettoyage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanPolicy {
    /// Garde les N générations les plus récentes (en plus de l'active et de celle du démarrage).
    Keep(u32),
    /// Supprime les générations plus vieilles que N jours.
    OlderThan(u32),
}

/// Bornes des arguments numériques.
pub const KEEP_RANGE: (u32, u32) = (1, 100);
pub const DAYS_RANGE: (u32, u32) = (1, 3650);

/// Verbe de l'assistant (liste fermée).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Apply(Mode),
    Rollback,
    SwitchTo(u32),
    Clean(CleanPolicy),
}

impl Verb {
    /// Arguments de la ligne de commande de l'assistant (inverse de [`parse_args`]).
    pub fn args(&self) -> Vec<String> {
        let v: Vec<String> = match self {
            Verb::Apply(m) => vec!["apply".into(), m.as_str().into()],
            Verb::Rollback => vec!["rollback".into()],
            Verb::SwitchTo(n) => vec!["switch-to".into(), n.to_string()],
            Verb::Clean(CleanPolicy::Keep(n)) => vec!["clean".into(), "keep".into(), n.to_string()],
            Verb::Clean(CleanPolicy::OlderThan(d)) => {
                vec!["clean".into(), "older-than".into(), d.to_string()]
            }
        };
        v
    }
}

/// Texte d'usage de l'assistant.
pub const USAGE: &str = "usage : nixos-flakes-helper apply switch|boot|test | rollback | switch-to <N> | clean keep <1-100> | clean older-than <1-3650>";

/// Entier décimal strict : chiffres ASCII seulement, sans zéro de tête, dans `[min, max]`.
pub fn parse_bounded(s: &str, min: u32, max: u32) -> Option<u32> {
    if s.is_empty() || s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    let n: u64 = s.parse().ok()?;
    let n = u32::try_from(n).ok()?;
    (min..=max).contains(&n).then_some(n)
}

/// Analyse stricte des arguments (sans le nom du programme). Tout le reste est refusé.
pub fn parse_args<S: AsRef<str>>(args: &[S]) -> std::result::Result<Verb, String> {
    let a: Vec<&str> = args.iter().map(AsRef::as_ref).collect();
    let bad = || Err(USAGE.to_string());
    match a.as_slice() {
        ["apply", mode] => Mode::parse(mode)
            .map(Verb::Apply)
            .ok_or_else(|| USAGE.into()),
        ["rollback"] => Ok(Verb::Rollback),
        // Numéro de génération : >= 1 (la borne haute est celle des numéros de nix).
        ["switch-to", n] => parse_bounded(n, 1, u32::MAX)
            .map(Verb::SwitchTo)
            .ok_or_else(|| USAGE.into()),
        ["clean", "keep", n] => parse_bounded(n, KEEP_RANGE.0, KEEP_RANGE.1)
            .map(|n| Verb::Clean(CleanPolicy::Keep(n)))
            .ok_or_else(|| USAGE.into()),
        ["clean", "older-than", d] => parse_bounded(d, DAYS_RANGE.0, DAYS_RANGE.1)
            .map(|d| Verb::Clean(CleanPolicy::OlderThan(d)))
            .ok_or_else(|| USAGE.into()),
        _ => bad(),
    }
}

// ---------------------------------------------------------------------------
// Protocole
// ---------------------------------------------------------------------------

/// Étape annoncée par l'assistant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Build,
    Profile,
    Activate,
    Rollback,
    Gc,
    Bootloader,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Build => "build",
            Step::Profile => "profile",
            Step::Activate => "activate",
            Step::Rollback => "rollback",
            Step::Gc => "gc",
            Step::Bootloader => "bootloader",
        }
    }

    fn parse(s: &str) -> Option<Step> {
        Some(match s {
            "build" => Step::Build,
            "profile" => Step::Profile,
            "activate" => Step::Activate,
            "rollback" => Step::Rollback,
            "gc" => Step::Gc,
            "bootloader" => Step::Bootloader,
            _ => return None,
        })
    }

    /// Libellé français.
    pub fn label(self) -> &'static str {
        match self {
            Step::Build => "Construction de la configuration…",
            Step::Profile => "Mise à jour du profil système…",
            Step::Activate => "Activation…",
            Step::Rollback => "Retour à la génération précédente…",
            Step::Gc => "Suppression des générations et nettoyage du store…",
            Step::Bootloader => "Mise à jour des entrées de démarrage…",
        }
    }
}

/// Issue finale d'une exécution de l'assistant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    Ok,
    RolledBack(String),
    Cancelled,
    Failed(String),
}

/// Ligne marqueur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Marker {
    Step(Step),
    Done(Done),
}

/// Raison sur une seule ligne, nettoyée.
fn one_line(reason: &str) -> String {
    let s: String = reason
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let s = sanitize_line(&s);
    if s.trim().is_empty() {
        "raison inconnue".into()
    } else {
        s.trim().to_string()
    }
}

impl Marker {
    /// Ligne du protocole (sans saut de ligne final).
    pub fn to_line(&self) -> String {
        match self {
            Marker::Step(s) => format!("{MARKER}step {}", s.as_str()),
            Marker::Done(Done::Ok) => format!("{MARKER}done ok"),
            Marker::Done(Done::Cancelled) => format!("{MARKER}done cancelled"),
            Marker::Done(Done::RolledBack(r)) => {
                format!("{MARKER}done rolled_back {}", one_line(r))
            }
            Marker::Done(Done::Failed(r)) => format!("{MARKER}done failed {}", one_line(r)),
        }
    }
}

/// Ligne reçue de l'assistant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Text(String),
    Marker(Marker),
}

/// Analyse une ligne reçue ; un marqueur mal formé devient du texte nettoyé.
pub fn parse_line(line: &str) -> Line {
    let Some(rest) = line.strip_prefix(MARKER) else {
        return Line::Text(sanitize_line(line));
    };
    let (word, arg) = rest.split_once(' ').unwrap_or((rest, ""));
    let marker = match word {
        "step" => Step::parse(arg).map(Marker::Step),
        "done" => {
            let (kind, reason) = arg.split_once(' ').unwrap_or((arg, ""));
            match (kind, reason) {
                ("ok", "") => Some(Marker::Done(Done::Ok)),
                ("cancelled", "") => Some(Marker::Done(Done::Cancelled)),
                ("rolled_back", r) => Some(Marker::Done(Done::RolledBack(one_line(r)))),
                ("failed", r) => Some(Marker::Done(Done::Failed(one_line(r)))),
                _ => None,
            }
        }
        _ => None,
    };
    marker.map_or_else(|| Line::Text(sanitize_line(line)), Line::Marker)
}

/// Retire les séquences d'échappement de terminal (CSI, OSC, ESC x) et les caractères de
/// contrôle (dont `\x1e`, qui ne peut donc jamais être injecté par un processus enfant),
/// sauf la tabulation ; tronque à [`MAX_LINE`] octets sur une frontière de caractère.
pub fn sanitize_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len().min(MAX_LINE));
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            match it.next() {
                // CSI : paramètres puis un octet final 0x40..=0x7e.
                Some('[') => {
                    for d in it.by_ref() {
                        if ('\x40'..='\x7e').contains(&d) {
                            break;
                        }
                    }
                }
                // OSC (et DCS, PM, APC) : jusqu'à BEL ou ESC \.
                Some(']' | 'P' | '^' | '_') => {
                    while let Some(d) = it.next() {
                        if d == '\x07' {
                            break;
                        }
                        if d == '\x1b' {
                            if it.peek() == Some(&'\\') {
                                it.next();
                            }
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if c.is_control() && c != '\t' {
            continue;
        }
        if out.len() + c.len_utf8() > MAX_LINE {
            break;
        }
        out.push(c);
    }
    out
}

/// Traduit une ligne `@nix {…}` (`--log-format internal-json`) en texte lisible, ou `None`
/// si elle ne mérite pas d'être affichée. Une ligne qui n'est pas `@nix` est renvoyée telle quelle.
pub fn nix_log_text(line: &str) -> Option<String> {
    let Some(json) = line.strip_prefix("@nix ") else {
        return Some(line.to_string());
    };
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let level = v
        .get("level")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(9);
    let text = match v.get("action").and_then(serde_json::Value::as_str)? {
        "msg" if level <= 3 => v.get("msg").and_then(serde_json::Value::as_str)?,
        "start" if level <= 3 => v.get("text").and_then(serde_json::Value::as_str)?,
        _ => return None,
    };
    let text = sanitize_line(text);
    (!text.trim().is_empty()).then_some(text)
}

// ---------------------------------------------------------------------------
// Résolution du dépôt système (assistant)
// ---------------------------------------------------------------------------

/// Cible de l'application : dépôt système canonique et attribut validé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub repo: PathBuf,
    pub attr: String,
}

impl Target {
    /// Installable de `nix build`.
    pub fn installable(&self) -> String {
        format!(
            "{}#nixosConfigurations.\"{}\".config.system.build.toplevel",
            self.repo.display(),
            self.attr
        )
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SystemFile {
    system_repo: Option<String>,
    system_attr: Option<String>,
    helper: Option<String>,
    apply_mode: Option<String>,
}

/// Attribut `^[A-Za-z0-9_][A-Za-z0-9._-]*$`, au plus 253 caractères.
pub fn valid_attr(attr: &str) -> bool {
    let mut b = attr.bytes();
    match b.next() {
        Some(c) if c.is_ascii_alphanumeric() || c == b'_' => {}
        _ => return false,
    }
    attr.len() <= 253 && b.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// Lit le fichier de défauts système. `require_root` : refuse un fichier qui n'appartient pas
/// à root ou modifiable par le groupe ou les autres. Absent : `Ok(None)`.
fn read_system_file(
    path: &Path,
    require_root: bool,
) -> std::result::Result<Option<SystemFile>, String> {
    use std::os::unix::fs::MetadataExt;
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} illisible : {e}", path.display())),
    };
    if require_root && (meta.uid() != 0 || meta.mode() & 0o022 != 0) {
        return Err(format!(
            "{} doit appartenir à root et n'être modifiable que par lui",
            path.display()
        ));
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("{} illisible : {e}", path.display()))?;
    toml::from_str(&text)
        .map(Some)
        .map_err(|e| format!("{} invalide : {e}", path.display()))
}

/// Résout la cible de l'assistant : `system_repo`/`system_attr` du fichier de défauts système,
/// sinon `legacy` s'il contient `flake.nix` ; attribut par défaut : nom d'hôte lu dans
/// `hostname_file`. Le dépôt est canonicalisé et doit contenir `flake.nix`.
pub fn resolve_target(
    system_file: &Path,
    legacy: &Path,
    hostname_file: &Path,
    require_root: bool,
) -> std::result::Result<Target, String> {
    let file = read_system_file(system_file, require_root)?.unwrap_or_default();
    let repo = match file.system_repo.filter(|s| !s.is_empty()) {
        Some(r) => {
            let p = PathBuf::from(&r);
            if !p.is_absolute() {
                return Err(format!("system_repo doit être un chemin absolu : « {r} »"));
            }
            p
        }
        None if legacy.join("flake.nix").is_file() => legacy.to_path_buf(),
        None => {
            return Err(format!(
                "aucun dépôt système : ni system_repo dans {}, ni {}/flake.nix",
                system_file.display(),
                legacy.display()
            ))
        }
    };
    let repo = repo
        .canonicalize()
        .map_err(|e| format!("dépôt système {} inaccessible : {e}", repo.display()))?;
    let s = repo.to_string_lossy();
    if s.contains(['#', '?', '"']) || s.chars().any(char::is_control) {
        return Err(format!("chemin de dépôt système refusé : « {s} »"));
    }
    if !repo.join("flake.nix").is_file() {
        return Err(format!("pas de flake.nix dans {}", repo.display()));
    }
    let attr = match file.system_attr.filter(|a| !a.is_empty()) {
        Some(a) => a,
        None => std::fs::read_to_string(hostname_file)
            .map_err(|e| format!("nom d'hôte illisible : {e}"))?
            .trim()
            .to_string(),
    };
    if !valid_attr(&attr) {
        return Err(format!("attribut de configuration invalide : « {attr} »"));
    }
    Ok(Target { repo, attr })
}

/// Cible que l'assistant retiendra sur cette machine (lecture seule, côté utilisateur).
pub fn system_target() -> std::result::Result<Target, String> {
    resolve_target(
        Path::new(SYSTEM_CONFIG),
        Path::new(LEGACY_REPO),
        Path::new(HOSTNAME_FILE),
        false,
    )
}

/// Mode d'application de la mise à niveau automatique : clé `apply_mode` du fichier de défauts
/// système (`switch` par défaut). Seuls `switch` et `boot` sont acceptés : `test` n'est jamais
/// autorisé sans mot de passe.
pub fn resolve_apply_mode(system_file: &Path) -> std::result::Result<Mode, String> {
    let file = read_system_file(system_file, false)?.unwrap_or_default();
    match file.apply_mode.as_deref().filter(|m| !m.is_empty()) {
        None => Ok(Mode::Switch),
        Some(m) => match Mode::parse(m) {
            Some(mode @ (Mode::Switch | Mode::Boot)) => Ok(mode),
            _ => Err(format!(
                "apply_mode invalide dans {} : « {m} » (attendu : switch ou boot)",
                system_file.display()
            )),
        },
    }
}

/// Mode d'application de la mise à niveau automatique sur cette machine.
pub fn system_apply_mode() -> std::result::Result<Mode, String> {
    resolve_apply_mode(Path::new(SYSTEM_CONFIG))
}

// ---------------------------------------------------------------------------
// Client (côté utilisateur)
// ---------------------------------------------------------------------------

/// Piste affichée quand l'assistant est introuvable.
pub const HELPER_HINT: &str = "activez le module NixOS (`services.nixos-flakes.enable` ou `interval`), qui écrit `helper = …` dans /etc/nixos-flakes/config.toml, ou lancez la CLI installée par Nix (son enveloppe définit NIXOS_FLAKES_HELPER).";

/// Résolution pure du chemin de l'assistant : clé `helper` du fichier système, sinon `env`.
pub fn resolve_helper_path(system_file: &Path, env: Option<String>) -> Result<PathBuf> {
    let from_file = read_system_file(system_file, false)
        .ok()
        .flatten()
        .and_then(|f| f.helper)
        .filter(|h| !h.is_empty());
    from_file
        .or(env.filter(|e| !e.is_empty()))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| {
            Error::Helper(format!(
                "introuvable (ni clé `helper` dans {}, ni {ENV_HELPER})\npiste : {HELPER_HINT}",
                system_file.display()
            ))
        })
}

/// Chemin de l'assistant sur cette machine.
pub fn helper_path() -> Result<PathBuf> {
    resolve_helper_path(Path::new(SYSTEM_CONFIG), std::env::var(ENV_HELPER).ok())
}

/// Ligne de commande complète : `[pkexec|sudo] <assistant> <verbe…>` (rien en root).
pub fn command_line(helper: &Path, verb: &Verb, privilege: Privilege, root: bool) -> Vec<String> {
    let mut v = Vec::new();
    if !root {
        v.push(
            match privilege {
                Privilege::Pkexec => "pkexec",
                Privilege::Sudo => "sudo",
            }
            .to_string(),
        );
    }
    v.push(helper.to_string_lossy().into_owned());
    v.extend(verb.args());
    v
}

/// Événement brut de l'assistant, pour suivre la progression (en plus des lignes lisibles).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperEvent<'a> {
    /// Étape annoncée (`\x1estep …`).
    Step(Step),
    /// Ligne `@nix {…}` de `nix build --log-format internal-json` (voir `crate::nixlog`).
    Nix(&'a str),
}

/// Lance l'assistant pour `verb` ; chaque ligne lisible va à `out`. `cancel` : drapeau qui,
/// levé, envoie `cancel` à l'assistant (seulement pris en compte pendant la construction) ;
/// `None` : drapeau de la portée d'annulation courante (`crate::cancel`), s'il y en a une.
pub fn run(
    verb: &Verb,
    privilege: Privilege,
    cancel: Option<&AtomicBool>,
    out: &mut dyn FnMut(&str),
) -> Result<Done> {
    run_observed(verb, privilege, cancel, out, &mut |_| {})
}

/// Comme [`run`], en transmettant aussi les événements bruts à `observe`.
pub fn run_observed(
    verb: &Verb,
    privilege: Privilege,
    cancel: Option<&AtomicBool>,
    out: &mut dyn FnMut(&str),
    observe: &mut dyn FnMut(HelperEvent<'_>),
) -> Result<Done> {
    let helper = helper_path()?;
    let argv = command_line(&helper, verb, privilege, crate::fsutil::is_root());
    let scoped = crate::cancel::current();
    run_argv(&argv, cancel.or(scoped.as_deref()), out, observe)
}

const TAIL: usize = 20;

enum Msg {
    Out(String),
    Err(String),
}

fn pump<R: std::io::Read + Send + 'static>(r: R, tx: mpsc::Sender<Msg>, stdout: bool) {
    thread::spawn(move || {
        let mut r = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match r.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let s = String::from_utf8_lossy(&buf);
                    let l = s.trim_end_matches(['\n', '\r']).to_string();
                    let m = if stdout { Msg::Out(l) } else { Msg::Err(l) };
                    if tx.send(m).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

/// Exécute `argv` (programme + arguments) selon le protocole de l'assistant.
pub(crate) fn run_argv(
    argv: &[String],
    cancel: Option<&AtomicBool>,
    out: &mut dyn FnMut(&str),
    observe: &mut dyn FnMut(HelperEvent<'_>),
) -> Result<Done> {
    let program = argv.first().cloned().unwrap_or_default();
    let mut cmd = crate::proc::command(&program);
    cmd.args(&argv[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = crate::proc::spawn_retry(&mut cmd, &program)?;
    let mut stdin = child.stdin.take();
    let (tx, rx) = mpsc::channel();
    if let Some(s) = child.stdout.take() {
        pump(s, tx.clone(), true);
    }
    if let Some(s) = child.stderr.take() {
        pump(s, tx.clone(), false);
    }
    drop(tx);

    let mut done: Option<Done> = None;
    let mut tail: VecDeque<String> = VecDeque::new();
    let mut sent_cancel = false;
    let mut handle = |line: String, from_stdout: bool, done: &mut Option<Done>| {
        let text = if from_stdout {
            match parse_line(&line) {
                Line::Marker(Marker::Step(s)) => {
                    observe(HelperEvent::Step(s));
                    s.label().to_string()
                }
                Line::Marker(Marker::Done(d)) => {
                    *done = Some(d);
                    return;
                }
                Line::Text(t) => {
                    if t.starts_with("@nix ") {
                        observe(HelperEvent::Nix(&t));
                    }
                    match nix_log_text(&t) {
                        Some(t) => t,
                        None => return,
                    }
                }
            }
        } else {
            sanitize_line(&line)
        };
        out(&text);
        if tail.len() == TAIL {
            tail.pop_front();
        }
        tail.push_back(text);
    };
    loop {
        if let (Some(flag), false) = (cancel, sent_cancel) {
            if flag.load(Ordering::Acquire) {
                sent_cancel = true;
                if let Some(s) = stdin.as_mut() {
                    let _ = s.write_all(b"cancel\n");
                    let _ = s.flush();
                }
            }
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Msg::Out(l)) => handle(l, true, &mut done),
            Ok(Msg::Err(l)) => handle(l, false, &mut done),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(stdin);
    let status = child.wait().map_err(|e| Error::Spawn {
        program: program.clone(),
        source: e,
    })?;
    let tail = Vec::from(tail).join("\n");
    let with_tail = |r: String| {
        if tail.is_empty() {
            r
        } else {
            format!("{r}\n{tail}")
        }
    };
    match done {
        Some(Done::Ok) if status.success() => Ok(Done::Ok),
        Some(Done::Ok) => Ok(Done::Failed(with_tail(format!(
            "l'assistant a annoncé un succès mais a terminé avec {status}"
        )))),
        Some(Done::RolledBack(r)) => Ok(Done::RolledBack(with_tail(r))),
        Some(Done::Failed(r)) => Ok(Done::Failed(with_tail(r))),
        Some(Done::Cancelled) => Ok(Done::Cancelled),
        None => Err(Error::Helper(match (program.as_str(), status.code()) {
            ("pkexec", Some(126)) => {
                "autorisation refusée ou annulée (pkexec, code 126) : rien n'a été fait".into()
            }
            ("pkexec", Some(127)) if tail.contains("authentication agent") => {
                "aucun agent polkit (fenêtre de mot de passe) n'est enregistré pour votre session : \
                 rien n'a été fait. Un agent lancé avant polkit, ou dont polkit a redémarré depuis \
                 (chaque reconstruction qui change les paquets le redémarre), doit se réenregistrer : \
                 rouvrez la session ou relancez l'agent, puis réessayez."
                    .into()
            }
            ("pkexec", Some(127)) => {
                "pkexec n'a pas pu obtenir l'autorisation ou lancer l'assistant (code 127) : rien n'a été fait".into()
            }
            (_, Some(EXIT_USAGE)) => with_tail("usage refusé par l'assistant (code 2)".into()),
            _ => with_tail(format!("l'assistant a terminé sans résultat ({status})")),
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    fn p(a: &[&str]) -> std::result::Result<Verb, String> {
        parse_args(a)
    }

    #[test]
    fn argv_accepts_closed_verbs() {
        assert_eq!(p(&["apply", "switch"]), Ok(Verb::Apply(Mode::Switch)));
        assert_eq!(p(&["apply", "boot"]), Ok(Verb::Apply(Mode::Boot)));
        assert_eq!(p(&["apply", "test"]), Ok(Verb::Apply(Mode::Test)));
        assert_eq!(p(&["rollback"]), Ok(Verb::Rollback));
        assert_eq!(p(&["switch-to", "42"]), Ok(Verb::SwitchTo(42)));
        assert_eq!(
            p(&["clean", "keep", "1"]),
            Ok(Verb::Clean(CleanPolicy::Keep(1)))
        );
        assert_eq!(
            p(&["clean", "keep", "100"]),
            Ok(Verb::Clean(CleanPolicy::Keep(100)))
        );
        assert_eq!(
            p(&["clean", "older-than", "3650"]),
            Ok(Verb::Clean(CleanPolicy::OlderThan(3650)))
        );
    }

    #[test]
    fn argv_rejects_everything_else() {
        for bad in [
            &[][..],
            &["apply"],
            &["apply", "switch; rm"],
            &["apply", "switch", "extra"],
            &["apply", "Switch"],
            &["apply", "dry-activate"],
            &["apply switch"],
            &["rollback", "1"],
            &["switch-to", "0"],
            &["switch-to", "-1"],
            &["switch-to", "+3"],
            &["switch-to", "03"],
            &["switch-to", "1e3"],
            &["switch-to", " 3"],
            &["switch-to", "٣"],
            &["switch-to", "99999999999"],
            &["switch-to"],
            &["clean", "keep", "0"],
            &["clean", "keep", "101"],
            &["clean", "older-than", "0"],
            &["clean", "older-than", "3651"],
            &["clean", "keep"],
            &["clean", "all"],
            &["--help"],
            &["apply", "switch", "--option", "x"],
        ] {
            assert!(p(bad).is_err(), "{bad:?} aurait dû être refusé");
        }
    }

    #[test]
    fn verb_args_roundtrip() {
        for v in [
            Verb::Apply(Mode::Boot),
            Verb::Rollback,
            Verb::SwitchTo(7),
            Verb::Clean(CleanPolicy::Keep(5)),
            Verb::Clean(CleanPolicy::OlderThan(30)),
        ] {
            assert_eq!(parse_args(&v.args()), Ok(v));
        }
    }

    #[test]
    fn markers_roundtrip_and_parse() {
        for m in [
            Marker::Step(Step::Build),
            Marker::Step(Step::Bootloader),
            Marker::Done(Done::Ok),
            Marker::Done(Done::Cancelled),
            Marker::Done(Done::RolledBack("activation échouée".into())),
            Marker::Done(Done::Failed("nix build (code 1)".into())),
        ] {
            assert_eq!(parse_line(&m.to_line()), Line::Marker(m));
        }
        // Raison multiligne : aplatie.
        let l = Marker::Done(Done::Failed("a\nb\x1b[31m".into())).to_line();
        assert_eq!(
            parse_line(&l),
            Line::Marker(Marker::Done(Done::Failed("a b".into())))
        );
        // Marqueurs mal formés : texte.
        assert!(matches!(parse_line("\x1estep fly"), Line::Text(_)));
        assert!(matches!(parse_line("\x1edone ok extra"), Line::Text(_)));
        assert!(matches!(parse_line("\x1edone"), Line::Text(_)));
        assert_eq!(parse_line("bonjour"), Line::Text("bonjour".into()));
        // Pas de marqueur sans préfixe.
        assert_eq!(parse_line("step build"), Line::Text("step build".into()));
    }

    #[test]
    fn sanitize_strips_escapes_and_controls() {
        assert_eq!(sanitize_line("\x1b[1;31merreur\x1b[0m"), "erreur");
        assert_eq!(sanitize_line("\x1b]0;titre\x07texte"), "texte");
        assert_eq!(sanitize_line("\x1b]8;;http://x\x1b\\lien"), "lien");
        assert_eq!(sanitize_line("a\x1edone ok"), "adone ok");
        assert_eq!(sanitize_line("\x1edone ok"), "done ok");
        assert_eq!(sanitize_line("tab\tok\r\x08"), "tab\tok");
        assert_eq!(sanitize_line("é"), "é");
        let long = "é".repeat(4000);
        let s = sanitize_line(&long);
        assert!(s.len() <= MAX_LINE && s.len() >= MAX_LINE - 1);
        assert!(s.chars().all(|c| c == 'é'));
    }

    #[test]
    fn nix_internal_json_is_translated() {
        assert_eq!(
            nix_log_text(
                r#"@nix {"action":"msg","level":0,"msg":"error: \u001b[31mboom\u001b[0m"}"#
            ),
            Some("error: boom".into())
        );
        assert_eq!(
            nix_log_text(
                r#"@nix {"action":"start","id":1,"level":3,"text":"building '/nix/store/x.drv'","type":105}"#
            ),
            Some("building '/nix/store/x.drv'".into())
        );
        assert_eq!(
            nix_log_text(r#"@nix {"action":"result","id":1,"type":101,"fields":["x"]}"#),
            None
        );
        assert_eq!(
            nix_log_text(r#"@nix {"action":"msg","level":5,"msg":"debug"}"#),
            None
        );
        assert_eq!(nix_log_text("@nix pas du json"), None);
        assert_eq!(nix_log_text("texte"), Some("texte".into()));
    }

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("depot");
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("flake.nix"), "{}").unwrap();
        let host = d.path().join("hostname");
        fs::write(&host, "machine\n").unwrap();
        let cfg = d.path().join("config.toml");
        (d, repo, host, cfg)
    }

    #[test]
    fn target_from_system_file_with_attr() {
        let (d, repo, host, cfg) = setup();
        fs::write(
            &cfg,
            format!(
                "system_repo = {:?}\nsystem_attr = \"portable\"\n",
                repo.display().to_string()
            ),
        )
        .unwrap();
        let t = resolve_target(&cfg, &d.path().join("absent"), &host, false).unwrap();
        assert_eq!(t.repo, repo.canonicalize().unwrap());
        assert_eq!(t.attr, "portable");
        assert!(t
            .installable()
            .ends_with("#nixosConfigurations.\"portable\".config.system.build.toplevel"));
    }

    #[test]
    fn apply_mode_from_system_file() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("config.toml");
        assert_eq!(
            resolve_apply_mode(&d.path().join("absent")),
            Ok(Mode::Switch)
        );
        fs::write(&cfg, "system_repo = \"/x\"\n").unwrap();
        assert_eq!(resolve_apply_mode(&cfg), Ok(Mode::Switch));
        fs::write(&cfg, "apply_mode = \"switch\"\n").unwrap();
        assert_eq!(resolve_apply_mode(&cfg), Ok(Mode::Switch));
        fs::write(&cfg, "apply_mode = \"boot\"\n").unwrap();
        assert_eq!(resolve_apply_mode(&cfg), Ok(Mode::Boot));
        for bad in ["test", "foo", "switch now"] {
            fs::write(&cfg, format!("apply_mode = {bad:?}\n")).unwrap();
            assert!(resolve_apply_mode(&cfg).is_err(), "{bad}");
        }
    }

    #[test]
    fn target_missing_file_falls_back_to_legacy_and_hostname() {
        let (d, repo, host, _) = setup();
        let t = resolve_target(&d.path().join("absent.toml"), &repo, &host, false).unwrap();
        assert_eq!(
            (t.repo, t.attr.as_str()),
            (repo.canonicalize().unwrap(), "machine")
        );
        // Ni fichier ni flake.nix historique : erreur.
        let err =
            resolve_target(&d.path().join("absent.toml"), d.path(), &host, false).unwrap_err();
        assert!(err.contains("aucun dépôt système"), "{err}");
    }

    #[test]
    fn target_rejects_bad_attr_paths_and_foreign_file() {
        let (d, repo, host, cfg) = setup();
        let r = repo.display().to_string();
        for bad in ["a b", "-x", ".x", "a;rm", "a\"b", "é"] {
            fs::write(
                &cfg,
                format!("system_repo = {r:?}\nsystem_attr = {bad:?}\n"),
            )
            .unwrap();
            assert!(
                resolve_target(&cfg, d.path(), &host, false).is_err(),
                "{bad}"
            );
        }
        fs::write(&host, "bad host\n").unwrap();
        fs::write(&cfg, format!("system_repo = {r:?}\n")).unwrap();
        assert!(resolve_target(&cfg, d.path(), &host, false).is_err());
        fs::write(&cfg, "system_repo = \"relatif\"\n").unwrap();
        assert!(resolve_target(&cfg, d.path(), &host, false).is_err());
        fs::write(&cfg, "system_repo = = invalide").unwrap();
        assert!(resolve_target(&cfg, d.path(), &host, false).is_err());
        // Dépôt sans flake.nix.
        fs::write(
            &cfg,
            format!("system_repo = {:?}\n", d.path().display().to_string()),
        )
        .unwrap();
        assert!(resolve_target(&cfg, d.path(), &host, false).is_err());
        // Fichier non possédé par root : refusé quand c'est exigé (sauf si les tests tournent en root).
        fs::write(&host, "machine\n").unwrap();
        fs::write(&cfg, format!("system_repo = {r:?}\n")).unwrap();
        if !crate::fsutil::is_root() {
            let err = resolve_target(&cfg, d.path(), &host, true).unwrap_err();
            assert!(err.contains("root"), "{err}");
        }
    }

    #[test]
    fn valid_attr_regex() {
        for ok in ["machine", "_x", "a.b-c_d", "9"] {
            assert!(valid_attr(ok), "{ok}");
        }
        for bad in ["", "-a", ".a", "a/b", "a b", "a\"", &"a".repeat(254)] {
            assert!(!valid_attr(bad), "{bad}");
        }
    }

    #[test]
    fn helper_path_resolution() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("config.toml");
        assert!(matches!(
            resolve_helper_path(&cfg, None),
            Err(Error::Helper(m)) if m.contains("piste")
        ));
        assert_eq!(
            resolve_helper_path(&cfg, Some("/env/helper".into())).unwrap(),
            PathBuf::from("/env/helper")
        );
        fs::write(
            &cfg,
            "helper = \"/nix/store/x/libexec/nixos-flakes-helper\"\n",
        )
        .unwrap();
        assert_eq!(
            resolve_helper_path(&cfg, Some("/env/helper".into())).unwrap(),
            PathBuf::from("/nix/store/x/libexec/nixos-flakes-helper")
        );
        fs::write(&cfg, "helper = \"relatif\"\n").unwrap();
        assert!(resolve_helper_path(&cfg, None).is_err());
    }

    #[test]
    fn command_line_prefixes() {
        let h = Path::new("/h");
        let v = Verb::Apply(Mode::Switch);
        assert_eq!(
            command_line(h, &v, Privilege::Pkexec, false),
            ["pkexec", "/h", "apply", "switch"]
        );
        assert_eq!(
            command_line(h, &v, Privilege::Sudo, false),
            ["sudo", "/h", "apply", "switch"]
        );
        assert_eq!(
            command_line(h, &v, Privilege::Sudo, true),
            ["/h", "apply", "switch"]
        );
    }

    fn script(d: &Path, body: &str) -> String {
        let s = d.join("faux-helper");
        fs::write(&s, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&s, fs::Permissions::from_mode(0o755)).unwrap();
        s.to_string_lossy().into_owned()
    }

    #[test]
    fn client_parses_markers_and_streams_lines() {
        let d = tempfile::tempdir().unwrap();
        let s = script(
            d.path(),
            r#"printf '\036step build\n'; echo '@nix {"action":"msg","level":1,"msg":"warning: dirty"}'; echo bruit >&2; printf '\036done ok\n'"#,
        );
        let mut lines = Vec::new();
        let r = run_argv(&[s], None, &mut |l| lines.push(l.to_string()), &mut |_| {}).unwrap();
        assert_eq!(r, Done::Ok);
        assert!(
            lines.contains(&Step::Build.label().to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"warning: dirty".to_string()), "{lines:?}");
        assert!(lines.contains(&"bruit".to_string()), "{lines:?}");
    }

    #[test]
    fn client_outcomes() {
        let d = tempfile::tempdir().unwrap();
        let s = script(
            d.path(),
            r#"echo détail; printf '\036done rolled_back activation\n'; exit 1"#,
        );
        match run_argv(&[s], None, &mut |_| {}, &mut |_| {}).unwrap() {
            Done::RolledBack(r) => assert!(r.starts_with("activation") && r.contains("détail")),
            o => panic!("{o:?}"),
        }
        let s = script(d.path(), "exit 3");
        assert!(matches!(
            run_argv(&[s], None, &mut |_| {}, &mut |_| {}),
            Err(Error::Helper(_))
        ));
        // Succès annoncé mais code non nul : échec.
        let s = script(d.path(), r#"printf '\036done ok\n'; exit 1"#);
        assert!(matches!(
            run_argv(&[s], None, &mut |_| {}, &mut |_| {}),
            Ok(Done::Failed(_))
        ));
        assert!(matches!(
            run_argv(
                &["/nonexistent/helper".into()],
                None,
                &mut |_| {},
                &mut |_| {}
            ),
            Err(Error::Spawn { .. })
        ));
    }

    #[test]
    fn client_sends_cancel() {
        let d = tempfile::tempdir().unwrap();
        let s = script(
            d.path(),
            r#"read l; if [ "$l" = cancel ]; then printf '\036done cancelled\n'; exit 1; fi; printf '\036done ok\n'"#,
        );
        let flag = AtomicBool::new(true);
        assert_eq!(
            run_argv(&[s], Some(&flag), &mut |_| {}, &mut |_| {}).unwrap(),
            Done::Cancelled
        );
    }
}
