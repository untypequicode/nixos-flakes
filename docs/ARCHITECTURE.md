# Architecture

`nixos-flakes` est un recueil d'outils Nix/NixOS écrits en Rust. Le vocabulaire est défini dans [`GLOSSARY.md`](../GLOSSARY.md) : l'utiliser tel quel dans le code, les messages et l'UI (français).

## Disposition

```
Cargo.toml                    workspace (members = crates/*)
crates/
  nixos-flakes-core/          lib : toute la logique (synchrone, sans async ; sous-module `nixconf` : édition des Fichiers de config Nix)
  nixos-flakes/               bin `nixos-flakes` : CLI (clap) + sous-commande `daemon` (tokio, axum, zbus, ksni) ;
                              bin `nixos-flakes-helper` : assistant privilégié (std + libc, installé dans libexec)
  <futur-outil>/              un crate par nouvel outil
pkgs/<outil>/                  outils non-Rust (ex. extension Firefox), packagés à la main via nix/extensions.nix
modules/                      modules NixOS : un fichier et un nom `nixosModules.<outil>` par outil (pas de module « default »)
dashboard/                    tableau de bord : SPA Nuxt (voir « Tableau de bord : interface web »)
nix/                          packaging (auto-découverte des crates ; nix/dashboard.nix pour la SPA)
docs/                         documentation
```

Règle : un crate binaire de `crates/` devient automatiquement un `package` et une `app` du flake. Ajouter un outil = `cargo new crates/mon-outil`.

## Contrat de `nixos-flakes-core`

Tout est synchrone. Les commandes longues prennent un callback `&mut dyn FnMut(&str)` qui reçoit chaque ligne de sortie (stdout+stderr fusionnés) ;. Erreurs : `thiserror` dans un type `Error` unique + `type Result<T>`. Chaque module est testé avec des dépôts temporaires (`tempfile`).

### `config`
```rust
pub struct Config {
    pub scan_roots: Vec<PathBuf>,        // défaut: [~, dépôt système par défaut s'il est hors de ~]
    pub scan_depth: u8,                  // défaut: 4
    pub system_repo: Option<PathBuf>,    // choix de l'utilisateur ; absent : voir la résolution ci-dessous
    pub system_attr: Option<String>,     // nixosConfigurations.<attr> ; absent : nom d'hôte
    pub tracked: BTreeSet<PathBuf>,      // dépôts suivis (hors système)
    pub ignored: BTreeSet<PathBuf>,      // ignorés définitivement
    pub check_interval_minutes: u32,     // défaut: 60
    pub dashboard_port: Option<u16>,     // absent : défauts système, sinon 7319
    pub browser_command: Option<String>, // `nixos-flakes open` ; absent : xdg-open
}
pub enum Role { System, Tracked, Detected, Ignored }
impl Config { pub fn dashboard_port_resolved(&self) -> (u16, PortSource); } // User | SystemDefault | Default
```

Port du tableau de bord : `dashboard_port` de la configuration utilisateur, sinon clé `dashboard_port` de `/etc/nixos-flakes/config.toml` (écrite par le module, option `services.nixos-flakes.dashboard.port`), sinon 7319.

Résolution du dépôt système (`Config::system_repo_resolved()`, seule source de vérité ; aucun `/etc/nixos` en dur ailleurs), par priorité : (a) `system_repo` de la configuration utilisateur ; (b) variable `NIXOS_FLAKES_SYSTEM_REPO` (et `NIXOS_FLAKES_SYSTEM_ATTR`) ; (c) fichier de défauts système `/etc/nixos-flakes/config.toml` (mêmes clés `system_repo`, `system_attr`, écrit par le module NixOS ; chemin surchargeable par `NIXOS_FLAKES_SYSTEM_DEFAULTS`) ; (d) `/etc/nixos` seulement s'il contient `flake.nix`. Sinon aucun dépôt système : les commandes échouent avec la piste « nixos-flakes set-system <chemin> » ou `services.nixos-flakes.flakePath`. La provenance (`SystemRepoSource`) est affichée par `status` et `doctor`. Les rôles sont comparés sur chemins canoniques (un lien `/etc/nixos` → `~/nixos` et sa cible désignent le même dépôt). Le dépôt système résolu est toujours listé, même hors des racines de scan.

```rust
impl Config {
    pub fn default_path() -> PathBuf;           // $XDG_CONFIG_HOME/nixos-flakes/config.toml
    pub fn load(path: &Path) -> Result<Config>; // fichier absent => Config::default()
    pub fn save(&self, path: &Path) -> Result<()>;
    pub fn role(&self, repo: &Path) -> Role;
    pub fn set_role(&mut self, repo: &Path, role: Role); // System est unique
}
```

### `scan`
```rust
pub fn scan(roots: &[PathBuf], max_depth: u8) -> Vec<PathBuf>;
```
Dossiers contenant un `flake.nix`, triés, dédoublonnés, chemins canonicalisés. Ignore `.git`, `target`, `node_modules`, `.direnv`, `result*`, `/nix`. Ne suit pas les liens symboliques de dossiers. Ne descend pas dans un dépôt flake trouvé sauf si un sous-dossier a son propre `flake.nix` (gérer le cas simplement : on continue la descente).

### `lock`
```rust
pub struct LockedInput { pub name: String, pub rev: Option<String>, pub last_modified: Option<i64> }
pub struct InputChange { pub name: String, pub old_rev: Option<String>, pub new_rev: Option<String>,
                         pub old_date: Option<i64>, pub new_date: Option<i64> }
pub fn parse_lock(json: &str) -> Result<Vec<LockedInput>>;   // ignore le nœud "root"
pub fn diff(old: &[LockedInput], new: &[LockedInput]) -> Vec<InputChange>; // changés, ajoutés, retirés
```

### `git`
```rust
pub struct GitState { pub is_repo: bool, pub branch: Option<String>,
                      pub dirty: Vec<String>,    // chemins modifiés/non suivis (hors flake.lock)
                      pub lock_dirty: bool }     // flake.lock modifié
pub fn state(repo: &Path) -> Result<GitState>;   // pas un dépôt git => is_repo=false, jamais d'erreur
pub fn commit_all(repo: &Path, message: &str, out: &mut dyn FnMut(&str)) -> Result<()>;
pub fn commit_lock(repo: &Path, message: &str, out: &mut dyn FnMut(&str)) -> Result<()>; // flake.lock seul
pub fn push(repo: &Path, out: &mut dyn FnMut(&str)) -> Result<()>;
pub fn fetch(repo: &Path, out: &mut dyn FnMut(&str)) -> Result<()>;      // git fetch
pub struct SyncStatus { branch, upstream: Option<String>, ahead: u32, behind: u32, dirty: Vec<String> }
pub fn sync_status(repo: &Path) -> Result<SyncStatus>;                  // sans réseau (voir fetch)
pub fn pull_ff(repo: &Path, out: &mut dyn FnMut(&str)) -> Result<()>;   // pull --ff-only ; Err(Error::Git) si arbre sale, divergence ou pas d'amont
pub fn lock_commit_message(changes: &[InputChange]) -> String;
```
S'appuie sur le binaire `git` (pas de libgit2).

### `nix`
```rust
pub struct UpdateReport { pub repo: PathBuf, pub changes: Vec<InputChange> }
/// Simule `nix flake update` SANS toucher au dépôt (--output-lock-file vers un fichier temporaire).
pub fn check(repo: &Path) -> Result<UpdateReport>;
/// `nix flake update` en utilisateur ; renvoie les changements réels.
pub fn update(repo: &Path, out: &mut dyn FnMut(&str)) -> Result<UpdateReport>;
/// Méthode d'élévation de l'assistant privilégié (et de l'écriture de fichiers root par `pkg`).
pub enum Privilege { Pkexec, Sudo }
```
Le chemin des binaires (`nix`, `git`, `pkexec`, `sudo`, `notify-send`) se résout via `PATH` ; `/run/wrappers/bin` est ajouté au `PATH` des sous-processus.

### `upgrade` (mise à niveau automatique)
```rust
pub fn upgrade(repo: &Path, privilege: Privilege, out: &mut dyn FnMut(&str)) -> Result<UpgradeOutcome>;
pub enum UpgradeOutcome { AlreadyUpToDate, Applied(UpdateReport), RolledBack { report: UpdateReport, reason: String } }
```
`upgrade_observed(repo, privilege, out, observe)` transmet en plus les événements bruts de l'assistant (`HelperEvent::Step`, `HelperEvent::Nix`) pour suivre la progression (démon). `repo` est le dépôt que l'assistant privilégié applique (`helper::system_target()`). Sauvegarde `flake.lock` en mémoire, `update` en utilisateur, puis `helper::run(apply <mode>)` si changement (`mode` = `apply_mode` de `config.toml` via `helper::system_apply_mode()`, `switch` par défaut ou `boot`) ; `upgrade`, `upgrade_observed` et `upgrade_inputs` prennent ce `mode`, et `applied_summary(mode, corps)` ajoute « (sera appliquée au prochain redémarrage) » en mode `boot`. En `boot`, le chemin d'échec est inchangé (l'assistant remet le profil, `flake.lock` restauré). `done rolled_back` (l'assistant a déjà réactivé la génération précédente) donne `RolledBack` ; `done failed`, `done cancelled` ou une erreur (autorisation refusée…) donnent une erreur. Dans tous les cas d'échec, le `flake.lock` d'origine est restauré côté utilisateur. Plus de retour arrière côté utilisateur : l'assistant le fait lui-même.

### `generations` (lecture seule)
```rust
pub struct Generation { number: u32, path: PathBuf, date: i64, nixos_version: Option<String>,
                        kernel_version: Option<String>, current: bool, booted: bool }
pub fn list() -> Result<Vec<Generation>>;                       // /nix/var/nix/profiles/system-*-link
pub fn list_in(profiles: &Path, booted: &Path) -> Result<Vec<Generation>>;   // injectable (tests)
pub fn deletable(gens: &[Generation], policy: CleanPolicy, now: i64) -> Vec<u32>;   // pure
```
`date` = mtime du lien ; `nixos_version` = `<système>/nixos-version` ; noyau = `kernel-modules/lib/modules/<v>`, sinon nom de la cible de `kernel`. `booted` compare les chemins résolus avec `/run/booted-system`. `deletable` ne retient jamais la génération active ni celle du démarrage ; `Keep(n)` garde les `n` plus récentes en plus d'elles, `OlderThan(j)` retient celles dont la date précède `now - j` jours. Partagée avec l'assistant (même calcul pour l'aperçu de `clean` et pour la suppression).

### `helper` (contrat de l'assistant privilégié)
Verbes (`Verb`, `parse_args`), protocole (`Marker`, `parse_line`, `sanitize_line`), résolution du dépôt (`resolve_target`) et client (`run`, et `run_observed` qui transmet aussi les étapes et les lignes `@nix` brutes). Voir « Assistant privilégié » plus bas.

### `cancel` (annulation coopérative)
```rust
pub fn scope<T>(flag: Arc<AtomicBool>, f: impl FnOnce() -> T) -> T;   // drapeau du thread courant
pub fn requested() -> bool;
```
Dans une portée, les commandes lancées par la bibliothèque (`nix`, `git`) ont leur propre groupe de processus ; dès que le drapeau est levé, le groupe reçoit SIGTERM puis SIGKILL après 5 s, et l'appel renvoie `Error::Cancelled`. `helper::run` sans drapeau explicite utilise celui de la portée (ligne `cancel` envoyée à l'assistant, prise en compte seulement pendant la construction). Hors portée (CLI) : aucun effet.

### `nixlog` (progression d'une construction)
`BuildProgress::feed(line) -> bool` analyse les lignes `@nix {…}` (`--log-format internal-json`) : activités globales `actBuilds` (104) et `actCopyPaths` (103, téléchargements), résultats `Progress` (105, `[fait, attendu, en cours, échoués]`), dérivation en cours (`actBuild`, 105) et sa phase (`SetPhase`, 104). `percent()` (constructions + téléchargements), `summary()` (« 3/4 constructions · 5/5 téléchargements »). Testé sur une vraie sortie de nix (`fixtures/nix-build-internal-json.log`).

### `closure_diff` (comparaison de générations)
`diff_generations(from, to) -> Result<Vec<ClosureChange>>` lance `nix store diff-closures` en utilisateur sur `/nix/var/nix/profiles/system-{N}-link` ; `parse(text)` est pure (fixture réelle `fixtures/diff-closures.txt`). `ClosureChange { name, old_versions, new_versions, size_delta_bytes: Option<i64>, kind: added|removed|changed|size }` ; `∅` = absent (liste vide), `ε` = version vide (`""`), tailles `KiB/MiB/GiB` binaires, couleurs ANSI retirées.

### `jobs` (opérations longues du démon)
`JobSpec` (description, JSON à étiquette `kind`, voir « Tableau de bord »), `JobState`, `Progress`, `Finish`, `JobSnapshot`, `LogRing` (2000 dernières lignes numérotées), `LogStore` (`$XDG_STATE_HOME/nixos-flakes/jobs/<id>.log`, 50 derniers gardés). Synchrone, partagé par le démon (exécution) et la CLI (délégation).

### `dashboard` (contrat démon / clients locaux)
`file_path()` = `$XDG_RUNTIME_DIR/nixos-flakes/dashboard.json`, `DashboardFile { url, token, pid }`, `write_file` (dossier 0700, fichier 0600, atomique), `read_file`, `remove_file(path, pid)`, `random_token()` (256 bits de `/dev/urandom`, hexadécimal), `constant_time_eq`, `url_encode`/`url_decode`, `safe_next` (redirection limitée à un chemin relatif de même origine).

### `status` (agrégation pour le démon et la CLI)
```rust
pub struct RepoStatus { pub path: PathBuf, pub role: Role, pub git: GitState,
                        pub pending: Option<Vec<InputChange>> /* None = pas encore vérifié */,
                        pub error: Option<String> }
pub fn status(path: &Path, role: Role, with_check: bool) -> RepoStatus;
```

### `waybar`
```rust
pub fn waybar_json(report: Result<&UpdateReport, &Error>) -> String; // {"text","tooltip","class"} compatible Waybar
```
Classes : `uptodate`, `outdated` (texte `❆ N`), `error` (texte `!`). Reprend le comportement de l'ancien script `nixos-check-flake-update`.

### `notify`
```rust
pub fn desktop(title: &str, body: &str, critical: bool); // notify-send, erreurs ignorées
pub fn desktop_with_action(title, body, critical, label: &str) -> bool; // --action=open=<label> --wait (≤ 30 min) ; vrai si cliqué ; repli sans bouton
```

### `daemon` (contrat démon / mise à niveau automatique / clients)
Constantes et types partagés (le démon lui-même est dans `crates/nixos-flakes/src/daemon/`). Voir « Démon » plus bas.
```rust
pub const BUS_NAME: &str;      // "io.github.untypequicode.NixosFlakes" (instance unique seulement)
pub fn status_file_path() -> Option<PathBuf>;   // `NIXOS_FLAKES_STATUS_FILE`, sinon $XDG_STATE_HOME (ou ~/.local/state)/nixos-flakes/upgrade.json
pub struct UpgradeRecord { outcome: UpgradeOutcomeKind, finished_at: i64, message: String }
pub fn write_upgrade_record(path, &UpgradeRecord) -> Result<()>;   // atomique, mode 0644
pub fn read_upgrade_record(path) -> Option<UpgradeRecord>;
pub struct DaemonStatus { state: StateKind, updates: u32, message: Option<String>,
                          checked_at: Option<i64>, checking: bool, upgrade: Option<UpgradeRecord> }
impl DaemonStatus { fn combine(..) -> Self; fn to_json(&self) -> String; fn from_json(&str) -> Result<Self> }
```
`status::repo_id(path)` : identifiant stable d'un dépôt (FNV-1a 64 bits du chemin canonique, 16 caractères hexadécimaux), utilisé par l'API.

### `icon`
Rendu procédural du flocon coloré de la zone de notification (`flake_rgba`, `flake_argb`), utilisé par le démon.

## CLI `nixos-flakes`

```
nixos-flakes list [--all]                 dépôts (suivis par défaut ; --all = + détectés)
nixos-flakes scan                         met à jour le cache des dépôts détectés
nixos-flakes check [PATH] [--waybar] [--local]      défaut: dépôt système
nixos-flakes update [PATH] [--commit] [--input N]… [--dry-run] [--local]   défaut: dépôt système
nixos-flakes apply [--mode switch|boot|test] [-y] [--sudo] [--local]   application du dépôt système (assistant privilégié)
nixos-flakes rollback [-y] [--sudo] [--local]       génération précédant l'active
nixos-flakes generations [--json]         générations du système
nixos-flakes switch-to N [-y] [--sudo] [--local]    active la génération N
nixos-flakes clean (--keep N | --older-than J) [-y] [--sudo] [--local]   nettoyage (aperçu, confirmation, puis assistant)
nixos-flakes upgrade [--notify] [--sudo] [-y] [--local]   mise à niveau automatique (utilisée par le minuteur utilisateur)
nixos-flakes sync [PATH] [--check]       fetch, avance/retard, puis pull --ff-only (--check : sans pull)
nixos-flakes track|untrack|ignore PATH    gestion des rôles
nixos-flakes set-system PATH [--attr NOM]   dépôt système (chemin relatif, ~, lien symbolique, espaces acceptés) et configuration nixosConfigurations.NOM
nixos-flakes open [--job ID | --page CHEMIN]   ouvre le tableau de bord (démarre le démon si besoin)
nixos-flakes daemon                     démon de session (voir plus bas)
```
Codes de sortie : 0 ok, 1 erreur, 2 usage, 3 annulé, 4 dépôt occupé, 5 délai, 10 mises à jour (`check --exit-code`). `check --waybar` sort toujours 0 avec un JSON.

**Délégation au démon.** `check`, `update` (hors `--dry-run`), `apply`, `rollback`, `switch-to`, `clean` et `upgrade` sont exécutés par le démon quand il répond (`dashboard.json` lisible, PID vivant, `GET /api/status` réussi) : la CLI crée le job (`POST /api/jobs`, jeton en `Authorization: Bearer`), affiche son journal en sondant `GET /api/jobs/{id}?since=N` toutes les 300 ms, puis sort avec le code du job (`succeeded` 0, `cancelled` 3, `failed`/`rolled_back` 1 ; 409 → 4). Le tableau de bord voit donc toutes ces opérations. Ctrl-C détache la CLI sans interrompre le job. Les confirmations (`-y`) restent posées par la CLI. `--local` force l'exécution dans la CLI ; `--sudo` aussi (sudo demande un terminal) ; un démon injoignable ou un dépôt qu'il ne connaît pas (404) donnent aussi une exécution locale. Pour `upgrade` délégué (minuteur), c'est le démon qui écrit `upgrade.json` et envoie la notification de fin ; `--notify` n'ajoute rien. `status` lit l'état du démon par `GET /api/status`.

**`open`** : lit `dashboard.json` ; s'il est absent ou que le démon ne répond pas, lance `systemctl --user start nixos-flakes-daemon` et attend au plus 10 s. Il demande ensuite un code d'ouverture à usage unique (`POST /api/auth/code`) et ouvre `URL/auth?token=<code>&next=<page>` (`--job ID` → `/jobs/<ID>`) avec `browser_command` (découpée par `shell-words`, sans shell, URL en dernier argument) ou `xdg-open`. Le paquet installe l'entrée de bureau « Gestion des flakes » (`nixos-flakes open`, icône `nixos-flakes`, hicolor scalable).

## Démon `nixos-flakes daemon`

Processus unique de fond de la session (service utilisateur systemd lié à `graphical-session.target`), sur un runtime tokio. Code : `crates/nixos-flakes/src/daemon/` (`app` état partagé, `jobs` file et exécution, `runner` exécutant réel, `http` serveur, `tray` icône, `events` bus SSE). Il :

- garantit l'instance unique en réclamant sans file d'attente le nom de bus de session `io.github.untypequicode.NixosFlakes` ; un second démon affiche un message et quitte avec le code 0. D-Bus ne sert plus qu'à cela et à l'icône (plus d'interface `GetStatus`/`CheckNow`/`StatusChanged`, voir ADR 0001) ;
- sert le tableau de bord et son API sur `127.0.0.1:<port>` (section suivante) ; si le port est pris, il le signale (journal, `GET /api/status` → `dashboard.error`, `doctor`) et continue sans HTTP ;
- possède les opérations longues (**jobs**, ci-dessous), qui continuent sans navigateur connecté ;
- vérifie le dépôt système et les dépôts suivis au démarrage, puis toutes les `check_interval_minutes` (0 = jamais en périodique), et dès que le fichier d'état de la mise à niveau change ; les résultats alimentent le cache des dépôts (`updates` de l'API) et l'état global ;
- envoie une notification de bureau quand une vérification révèle des mises à jour jamais signalées depuis son démarrage, et à la fin des jobs (voir « Jobs ») ;
- surveille `upgrade.json` (sondage toutes les 5 s) : `outcome` `up_to_date`, `applied`, `rolled_back`, `failed` ; une dernière mise à niveau en échec place l'état global en erreur jusqu'à la suivante ;
- héberge l'icône d'état (`ksni`).

À l'arrêt (SIGTERM/SIGINT) : fermeture de l'icône, arrêt du serveur, suppression de `dashboard.json`, puis sortie sans attendre les tâches bloquantes restantes (2 s au plus).

### Jobs

Un job est une opération (`JobSpec`, voir l'API) avec un identifiant (`<horodatage>-<n>`), un état (`queued`, `running`, `succeeded`, `failed`, `cancelled`, `rolled_back`), des horodatages, une progression, un journal en mémoire (2000 dernières lignes, numérotées) et un journal complet `$XDG_STATE_HOME/nixos-flakes/jobs/<id>.log` (50 derniers fichiers gardés). Règles :

- un seul job actif par dépôt (409 sinon ; une vérification complète ne bloque qu'une autre vérification complète) ; le verrou inter-processus `repo_lock` est en plus pris par l'exécutant (CLI `--local` ou minuteur concurrents → `failed` avec piste) ;
- les jobs privilégiés (`apply`, `upgrade`, `rollback`, `switch_to`, `clean`) sont sérialisés : le suivant attend à l'état `queued` ;
- annulation : tout job `queued` ; en cours, seulement `check`, `update`, `fetch`, `sync`, `push` (le groupe de processus de `nix`/`git` est tué, `crate::cancel`) et `apply`/`upgrade` (ligne `cancel` à l'assistant, effective pendant la construction ; pendant la mise à jour de `upgrade`, `flake.lock` est restauré). `commit`, `rollback`, `switch_to`, `clean` et `pkg_*` ne sont pas annulables ;
- progression : `phase` = étape de l'assistant (`step …`, libellé français), `percent`/`detail`/`current` = lignes `@nix` de la construction (`nixlog`) ;
- diffusion throttlée : les lignes de journal et les changements de progression sont regroupés et émis au plus toutes les 100 ms par job (événements SSE `log` et `job`) ;
- les privilèges passent par `pkexec` (jamais sudo dans le démon) ;
- notification de fin (`notify-send --action=open=Ouvrir --wait`, repli sans bouton) : tout échec ou retour arrière ; les succès sauf `check`/`fetch` et sauf les jobs lancés depuis la CLI (déjà affichés dans le terminal), la mise à niveau exceptée. « Ouvrir » ouvre la page `/jobs/<id>` (même chemin que `nixos-flakes open --job <id>`, avec un code à usage unique) ;
- `upgrade` : le démon écrit `upgrade.json` (comme `nixos-flakes upgrade` en local) ; tourne avec la priorité du démon (le `Nice`/IO idle de l'unité du minuteur ne s'applique pas à un job délégué).

### Icône d'état

Flocon vert (à jour ou inconnu), orange (mises à jour), rouge (erreur). Clic gauche (`activate`) : ouvre le tableau de bord. Menu (pas de « Quitter ») : ligne d'état (« 3 mises à jour disponibles · vérifié il y a 12 min », ou le job en cours et son pourcentage) ; sous-menu des inputs en attente ; Vérifier maintenant (job `check` complet), Mettre à jour, Appliquer (switch), Mettre à niveau, Synchroniser ; sous-menu Générations (5 plus récentes avec « active »/« démarrage », activer l'une d'elles, « Revenir à la précédente », « Toutes les générations… ») ; Ouvrir le tableau de bord, Ouvrir un terminal dans le dépôt système ; si le minuteur `nixos-flakes-upgrade.timer` existe : prochaine exécution (`systemctl --user show … -p NextElapseUSecRealtime --timestamp=unix`, rafraîchie chaque minute) et « Suspendre jusqu'à la prochaine session » / « Reprendre » (`systemctl --user stop|start` du minuteur, non persistant). Les actions créent des jobs par le même chemin que l'API (`origin: "tray"`) et sont grisées pendant un job conflictuel (dépôt système occupé, ou opération privilégiée en cours).

## Assistant privilégié `nixos-flakes-helper`

Second binaire du crate `nixos-flakes` (`src/helper/`), installé par Nix dans `$out/libexec/nixos-flakes-helper`, **sans** enveloppe (voir `docs/adr/0003-*`). Il ne dépend que de la std, de `libc` et des modules `helper`/`generations` du cœur (ni tokio ni zbus sur son chemin).

**Démarrage** : refuse de tourner si l'euid n'est pas 0 (code 1). Vide tout l'environnement puis pose `PATH=/run/current-system/sw/bin:/run/wrappers/bin`, `HOME=/root`, `LANG=C.UTF-8`, dossier `/`, umask 022 ; ignore SIGINT/SIGHUP/SIGQUIT/SIGTSTP (un Ctrl-C de la session n'interrompt pas l'action) ; prend le verrou `/run/nixos-flakes-helper.lock` (une seule action à la fois). Chaque enfant : stdin nul, groupe de processus propre, signaux par défaut.

**Verbes** (liste fermée, analyse stricte : chiffres ASCII seulement, sans zéro de tête, bornes ; tout le reste → usage, code 2) :

| Verbe | Effet |
|---|---|
| `apply switch\|boot\|test` | `nix build --no-link --print-out-paths --log-format internal-json -v '<dépôt>#nixosConfigurations."<attr>".config.system.build.toplevel'` (annulable) ; chemin de sortie validé (élément direct de `/nix/store`, `bin/switch-to-configuration` présent) ; pour switch/boot `nix-env -p /nix/var/nix/profiles/system --set <sortie>` ; activation. Si l'activation échoue après le changement de profil : `--switch-generation <précédente>` puis réactivation de celle-ci (même mode) → `done rolled_back`. `apply` se suffit à lui-même : la mise à niveau automatique n'a jamais besoin de `rollback`. |
| `rollback` | génération existante précédant l'active : `--switch-generation`, activation `switch` (retour à l'ancienne si échec). |
| `switch-to <N>` | idem pour la génération `N`, qui doit exister. |
| `clean keep <1-100>` / `clean older-than <1-3650>` | `generations::deletable` (jamais l'active ni celle du démarrage) → `nix-env -p … --delete-generations <n…>` (numéros explicites), `nix-store --gc`, puis `/run/current-system/bin/switch-to-configuration boot`. Rien à supprimer : message et `done ok`. |

**Activation** : `systemd-run --unit=nixos-flakes-switch-<pid>-<k> --description=… --collect --wait --quiet --no-ask-password --service-type=exec --property=SyslogIdentifier=nixos-flakes-switch -- <système>/bin/switch-to-configuration <mode>`. L'unité transitoire survit à la fin de la session et de l'assistant (pas de `--pipe` : une écriture vers un tube fermé pourrait faire échouer l'activation). Son journal (`journalctl -u <unité> --since @<début>`) est ensuite relu et transmis.

**Résolution du dépôt** (`helper::resolve_target`) : uniquement `/etc/nixos-flakes/config.toml` (clés `system_repo`, `system_attr` ; fichier refusé s'il n'appartient pas à root ou est modifiable par le groupe ou les autres), sinon `/etc/nixos` s'il contient `flake.nix`. Attribut par défaut : `/proc/sys/kernel/hostname`. Jamais l'environnement, la configuration utilisateur ni la ligne de commande. Attribut validé par `^[A-Za-z0-9_][A-Za-z0-9._-]*$` (≤ 253), dépôt canonicalisé (sans `#`, `?`, `"` ni caractère de contrôle, `flake.nix` présent). Dépôt n'appartenant pas à root : `safe.directory` (dépôt et racine git) via `GIT_CONFIG_COUNT/KEY_n/VALUE_n` pour `nix build` (le module le déclare aussi dans `/etc/gitconfig` pour libgit2).

**Annulation** : un fil lit stdin ; seule la ligne `cancel` compte, et seulement pendant `nix build` (le groupe de processus reçoit SIGTERM puis SIGKILL après 10 s → `done cancelled`). La fin de stdin n'interrompt jamais rien.

**Protocole de sortie** (stdout ; types et analyse dans `nixos_flakes_core::helper`) : lignes ordinaires nettoyées (séquences d'échappement de terminal et caractères de contrôle retirés, dont `\x1e` : un enfant ne peut pas forger de marqueur ; 4096 octets au plus) ; les lignes `@nix {…}` de nix passent telles quelles. Marqueurs, préfixés de `\x1e` : `step <build|profile|activate|rollback|gc|bootloader>`, puis exactement un `done ok`, `done rolled_back <raison>`, `done cancelled` ou `done failed <raison>` (raison sur une ligne). Code 0 seulement sur `done ok`.

**Côté utilisateur** (`helper::run`) : `pkexec <assistant> <verbe…>` (`sudo` avec `Privilege::Sudo`, l'assistant directement en root), stdout analysé (étapes traduites en français, `@nix` filtrés par `nix_log_text`), stderr transmis, issue renvoyée en `Done` (les 20 dernières lignes sont jointes à la raison d'un échec). Sans marqueur `done` : erreur (`pkexec` 126/127 = autorisation refusée, rien n'a été fait). Chemin de l'assistant : clé `helper` de `/etc/nixos-flakes/config.toml` (écrite par le module), sinon `NIXOS_FLAKES_HELPER` (posée par l'enveloppe Nix de la CLI sur l'assistant du même paquet), sinon erreur avec piste. `helper::system_target()` prédit côté utilisateur la cible de l'assistant (même fichier) : `apply`/`upgrade` l'affichent, avertissent si le dépôt système de l'utilisateur diffère, et `upgrade` met à jour précisément ce dépôt.

**Polkit** : le paquet installe `share/polkit-1/actions/io.github.untypequicode.nixos-flakes.policy`, générée avec le vrai chemin de l'assistant dans `org.freedesktop.policykit.exec.path` (pkexec compare cette annotation au chemin réel du programme). Action `io.github.untypequicode.nixos-flakes.helper` : `allow_any=no`, `allow_inactive=no`, `allow_active=auth_admin_keep`. Quand `interval` est défini, le module ajoute une règle qui renvoie `YES` seulement si l'action est la nôtre, `subject.user == user`, `program == <assistant>` et `command_line == "<assistant> apply <applyMode>"`. Format vérifié dans les sources de pkexec (polkit 127, `src/programs/pkexec.c`) : `program` = `realpath` du programme, `command_line` = `g_strjoinv(" ", argv)` où `argv[0]` est le chemin tel que passé à pkexec (absolu ici, celui de `config.toml`, identique à celui de la règle). pkexec prévient que `command_line` n'est pas fiable pour la sécurité (jointure par espaces ambiguë) : la règle s'appuie donc aussi sur `program`, et l'assistant refuse tout autre découpage (`["apply switch"]`, arguments en trop…). Tout le reste retombe sur `auth_admin_keep`.

**Contexte de pkexec** (vérifié par le test en machine virtuelle, voir « Tests ») : lancé depuis un service utilisateur systemd (démon, minuteur), pkexec n'a ni session logind, ni terminal (`TTY=unknown`), ni agent d'authentification. Le sujet polkit est le processus parent de pkexec ; la règle ne teste que `subject.user`, `program` et `command_line` (ni `subject.local` ni `subject.active`) et renvoie donc `YES` sans session : `apply <applyMode>` est autorisé. Toute autre commande retombe sur `auth_admin_keep`, qui exige un agent : sans agent, pkexec échoue (« Not authorized », code 127) sans rien lancer. pkexec exige d'être setuid root (enveloppe `/run/wrappers/bin/pkexec`, voir le module) ; `doctor` signale un pkexec trouvé sans ce bit.

Limite assumée : le dépôt système est modifiable par son propriétaire, et `apply <applyMode>` sans mot de passe applique ce qu'il contient ; la règle n'est donc posée que pour `user`, qui contrôle déjà ce dépôt.

## Tableau de bord : serveur et API HTTP

Interface web (SPA Nuxt générée en statique, voir « Tableau de bord : interface web ») servie par le démon ; c'est la seule interface graphique (ADR 0001). Cette section est le contrat complet entre le démon et la SPA (et la CLI).

### Serveur

- Écoute **uniquement** `127.0.0.1:<port>` ; port = `dashboard_port` utilisateur, sinon défauts système (`services.nixos-flakes.dashboard.port`), sinon 7319. Port occupé : message clair, le démon continue sans HTTP (`GET /api/status` n'est alors pas joignable ; `doctor` et le journal le signalent). Changer de port demande de redémarrer le démon (`settings.dashboard_port.restart_needed`).
- À chaque démarrage : jeton aléatoire de 256 bits écrit dans `$XDG_RUNTIME_DIR/nixos-flakes/dashboard.json` (dossier 0700, fichier 0600, atomique) : `{"url":"http://127.0.0.1:7319","token":"<64 hex>","pid":1234}` ; fichier supprimé à l'arrêt propre. Un second secret, distinct, sert de valeur au cookie de session.
- Fichiers statiques : dossier `NIXOS_FLAKES_DASHBOARD_DIR` (posé par le module via `services.nixos-flakes.dashboard.package`). Tout chemin hors `/api` et `/auth` : fichier s'il existe, sinon `index.html` (repli SPA), sauf sous `/_nuxt/` (404). Types MIME selon l'extension. `Cache-Control: no-cache` pour `index.html` et les fichiers hors `_nuxt` ; `public, max-age=31536000, immutable` pour `/_nuxt/*`. Chemins décodés, segments `..`, cachés (`.x`), `\` et caractères de contrôle refusés (404). Dossier absent ou sans `index.html` : page HTML minimale « Tableau de bord non installé » (l'API reste servie).

### Sécurité (toutes les requêtes)

Contrôles dans cet ordre ; une erreur a le format d'erreur de l'API :

1. `Host` doit valoir exactement `127.0.0.1:<port>` ou `localhost:<port>` (rebinding DNS) → sinon **421**.
2. `/api/*` exige `Authorization: Bearer <jeton>` (CLI) **ou** le cookie `nf_session` → sinon **401**. Comparaisons en temps constant.
3. Requêtes modifiantes (`POST`, `PUT`, `DELETE`, `PATCH`, sur tout chemin) : `Origin`, s'il est présent, doit valoir `http://127.0.0.1:<port>` ou `http://localhost:<port>` → sinon **403** ; absent, il n'est toléré qu'avec le jeton Bearer → sinon **403**. Puis `Content-Type: application/json` obligatoire (paramètres comme `; charset=utf-8` acceptés), **même sans corps** (`/cancel`, `DELETE`) → sinon **415**.
4. En-têtes de toute réponse : `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`, `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'` (la SPA ne doit charger aucune ressource externe ni script en ligne).

**Ouverture** : `GET /auth?token=<jeton ou code>&next=<chemin>` → **303** vers `next` (seulement un chemin relatif de même origine : commence par `/`, ni `//` ni `\` ; sinon `/`), avec `Set-Cookie: nf_session=<secret>; HttpOnly; SameSite=Strict; Path=/` et `Cache-Control: no-store`. Jeton invalide : **401** avec une page HTML expliquant de relancer `nixos-flakes open`. Le jeton principal est accepté, ainsi qu'un **code à usage unique** valable 2 min (`POST /api/auth/code`) : `nixos-flakes open`, l'icône et les notifications utilisent ces codes pour que le jeton principal n'apparaisse jamais dans la ligne de commande du navigateur (lisible par les autres utilisateurs via `/proc`). Le cookie vaut jusqu'au redémarrage du démon ; ensuite toute requête `/api` répond 401 et la SPA doit inviter à rouvrir le tableau de bord (« nixos-flakes open », entrée de bureau ou icône). Limite connue : les cookies ne sont pas isolés par port, un autre service local en HTTP sur 127.0.0.1 reçoit donc aussi `nf_session`.

### Conventions

- Corps JSON en UTF-8 (2 Mio au plus). Horodatages : Unix en secondes (`null` si inconnus). Identifiants de dépôt : `status::repo_id` (16 hex, stable). Identifiants de job : `"<horodatage>-<n>"`.
- Erreur : `{"error": "message en français", "piste": "conseil" | null}` avec le code : **400** requête invalide, **401** non authentifié, **403** origine refusée ou action réservée, **404** dépôt/job/route inconnu, **405** méthode, **409** conflit (opération déjà en cours sur le dépôt, job non annulable ou terminé, jeton géré par Nix), **415** Content-Type, **421** hôte, **500** erreur interne, **502** source distante (recherche de paquets), **503** configuration illisible ou terminal introuvable.

### Types JSON

```text
DaemonStatus  { state: "unknown"|"up_to_date"|"updates"|"error", updates: int, message: str|null,
                checked_at: int|null, checking: bool,
                upgrade: { outcome: "up_to_date"|"applied"|"rolled_back"|"failed", finished_at: int, message: str } | null }
Change        { name: str, old_rev: str|null, new_rev: str|null, old_date: int|null, new_date: int|null }
                (old_rev null = input ajouté ; new_rev null = retiré)
Git           { is_repo: bool, branch: str|null, dirty: [str], lock_dirty: bool }   (dirty : hors flake.lock)
Repo          { id: str, path: str, name: str, role: "system"|"tracked"|"detected"|"ignored", git: Git,
                updates: [Change]|null   (null = jamais vérifié ; dernière vérification connue du démon),
                checked_at: int|null, error: str|null   (erreur de la dernière vérification),
                job: str|null   (job actif sur ce dépôt) }
RepoDetail    Repo + { inputs: [{ name, rev, short_rev, last_modified, kind, url, follows: bool }],
                inputs_error: str|null,
                sync: { branch, upstream: str|null, ahead: int, behind: int, dirty: [str], summary: str } | null,
                sync_error: str|null }   (sync : sans réseau, depuis le dernier fetch ; null hors git)
Progress      { phase: str|null, percent: 0..100|null, detail: str|null, current: str|null }
Job           { id, kind, label: str, spec: JobSpec, repo: str|null (chemin), repo_id: str|null,
                state: "queued"|"running"|"succeeded"|"failed"|"cancelled"|"rolled_back",
                origin: "dashboard"|"cli"|"tray", created_at: int, started_at: int|null, finished_at: int|null,
                progress: Progress, cancellable: bool, cancel_requested: bool,
                summary: str|null (succès), error: str|null, piste: str|null, result: object|null,
                log_lines: int (lignes émises au total) }
Generation    { number: int, path: str, date: int, nixos_version: str|null, kernel_version: str|null,
                current: bool, booted: bool }
ClosureChange { name: str, old_versions: [str], new_versions: [str], size_delta_bytes: int|null,
                kind: "added"|"removed"|"changed"|"size" }   ("" = version vide)
TimerInfo     { installed: bool, active: bool, next_run: int|null }
```

**JobSpec** (corps de `POST /api/jobs`, objet à étiquette `kind` ; champ inconnu → 400 ; `repo` = identifiant de dépôt, absent = dépôt système) :

| `kind` | Champs | Annulable | `result` en cas de succès |
|---|---|---|---|
| `check` | `repo?` (absent : dépôt système **et** dépôts suivis) | oui | `{repos: [{id, path, updates: [Change]\|null, error: str\|null}]}` |
| `update` | `repo?`, `inputs?: [str]` (vide = tous), `commit?: bool` | oui | `{changes: [Change], committed: bool}` |
| `commit` | `repo?`, `message?: str`, `all?: bool` (`all` exige `message` ; sinon `flake.lock` seul) | non | `null` |
| `push` | `repo?` | oui | `null` |
| `fetch` | `repo?` | oui | `{branch, upstream, ahead, behind, dirty, summary}` |
| `sync` | `repo?` (fetch puis `pull --ff-only`) | oui | idem `fetch` (état avant le pull) |
| `apply` | `mode?: "switch"\|"boot"\|"test"` (défaut switch) | oui (construction) | `null` |
| `upgrade` | — | oui (mise à jour, construction) | `{changes: [Change]}` (aussi en `rolled_back`) |
| `rollback` | — | non | `null` |
| `switch_to` | `generation: int ≥ 1` (doit exister) | non | `null` |
| `clean` | exactement un de `keep: 1..100`, `older_than_days: 1..3650` | non | `{deleted: [int]}` |
| `pkg_add` / `pkg_remove` | `repo?`, `name`, `file` (relatif au dépôt), `location` (id d'Emplacement) | non | `{files: [str]}` |
| `pkg_move` | `repo?`, `name`, `from_file`, `from_location`, `to_file`, `to_location` | non | `{files: [str]}` |

Un job `rolled_back` porte `error` (cause de l'échec d'activation) et `piste`.

### Routes

| Méthode et chemin | Corps / paramètres | Réponse (succès) | Erreurs |
|---|---|---|---|
| `GET /api/status` | — | 200 `{version, daemon: DaemonStatus, config_path, config_error: str\|null, system_repo: {id, path, source: "user"\|"env"\|"system-default"\|"legacy", attr: str\|null}\|null, helper_target: {repo, attr}\|null, helper_target_error: str\|null, dashboard: {url, port, error, piste}, jobs: [Job] (actifs), auto_upgrade: TimerInfo}` | — |
| `GET /api/repos` | — | 200 `{repos: [Repo]}` : système, suivis, détectés (dernier scan, fait à la première demande), ignorés | 503 |
| `POST /api/scan` | `{}` | 200 `{repos: [Repo]}` après un nouveau scan des racines | 503 |
| `GET /api/repos/{id}` | — | 200 `{repo: RepoDetail}` | 404 |
| `POST /api/repos/{id}/role` | `{role: "system"\|"tracked"\|"detected"\|"ignored", attr?: str}` (`attr` : `nixosConfigurations.<attr>`, avec `system`) | 200 `{repo: Repo}` | 400, 404 |
| `POST /api/jobs` | JobSpec | **202** `{job: Job}` (état `queued`) | 400, 404 (dépôt), 409 |
| `GET /api/jobs` | — | 200 `{jobs: [Job]}` du plus récent au plus ancien (100 terminés au plus, depuis le démarrage) | — |
| `GET /api/jobs/{id}` | `?since=N` (défaut 0) | 200 `{job: Job, log: {start: int, next: int, lines: [str]}}` : lignes de numéro ≥ `since` encore en mémoire (`start` > `since` = lignes perdues) ; `next` = numéro de la prochaine ligne | 404 |
| `POST /api/jobs/{id}/cancel` | `{}` | **202** `{job: Job}` (`cancel_requested: true`) | 404, 409 |
| `GET /api/jobs/{id}/log` | — | 200 `text/plain` : journal complet (fichier, sinon mémoire) | 404 |
| `GET /api/generations` | — | 200 `{generations: [Generation]}` de la plus récente à la plus ancienne | 500 |
| `GET /api/generations/diff` | `?from=N&to=M` | 200 `{from, to, changes: [ClosureChange]}` | 400 (génération inconnue), 500 |
| `GET /api/packages` | `?repo=ID` (défaut : dépôt système) | 200 `{repo: id, path, files: [{file, locations: [{id, attr_path, scope: str\|null, read_only: str\|null (raison), packages: [{name, simple: bool}]}]}]}` | 400, 404 |
| `GET /api/packages/search` | `?q=texte&limit=N` (1..100, défaut 20) | 200 `{results: [{attr, name, version, description, license: str\|null, from_cache: bool}]}` | 400, 502 |
| `POST /api/packages/preview` | JobSpec `pkg_*` | 200 `{changes: [{file, diff: str (unifié)}], nix_checked: bool}` ; rien n'est écrit (l'écriture = le job du même corps) | 400, 404 |
| `GET /api/settings` | — | 200 Settings (ci-dessous) | 503 |
| `PUT /api/settings` | champs partiels : `scan_roots: [chemin absolu ou ~/…]`, `scan_depth: 1..10`, `check_interval_minutes: 0..10080`, `dashboard_port: 1024..65535\|null`, `browser_command: str\|null` | 200 Settings | 400 (champ inconnu ou invalide) |
| `PUT /api/settings/github-token` | `{token: str}` | 200 `{github_token: Token}` | 400, 409 (jeton fourni par Nix) |
| `DELETE /api/settings/github-token` | `{}` ou vide (Content-Type JSON) | 200 `{github_token: Token}` | — |
| `POST /api/auto-upgrade` | `{active: bool}` | 200 `{auto_upgrade: TimerInfo}` : `systemctl --user start\|stop` du minuteur `nixos-flakes-upgrade.timer`, jusqu'à la prochaine session (non persistant, comme l'icône d'état) | 400/422 (corps invalide), 409 (minuteur non installé), 500 |
| `POST /api/open-terminal` | `{repo?: id}` (défaut : dépôt système) | **202** `{terminal: str}` : `xdg-terminal-exec`, sinon `$TERMINAL`, sinon un terminal courant, détaché, dossier courant = dépôt | 404, 503 |
| `POST /api/auth/code` | `{}` (jeton Bearer seulement) | 200 `{code: str}` à usage unique, 2 min | 403 avec le cookie |
| `GET /api/events` | — | flux SSE (ci-dessous) | — |

Settings : `{config_path, scan_roots: [str], scan_depth, check_interval_minutes, dashboard_port: {configured: int|null, system_default: int|null, effective: int, source: "user"|"system_default"|"default", listening: int|null, restart_needed: bool}, browser_command: str|null, github_token: Token}` ; Token : `{present: bool, source: "file"|"dashboard"|"system"|"none", path: str|null, readable: bool|null (fichier système), editable: bool}` — le jeton n'est jamais renvoyé.

### Événements (`GET /api/events`, Server-Sent Events)

`Content-Type: text/event-stream`. Dès la connexion : un événement `status`. Puis, chaque événement avec `id:` croissant, `event:` et `data:` (JSON sur une ligne) :

| `event` | `data` | Quand |
|---|---|---|
| `status` | DaemonStatus | changement de l'état global |
| `repos` | `{ids: [str]}` (vide = tous) | cache, rôles, état git ou réglages changés : relire `/api/repos` (ou `/api/repos/{id}`) |
| `job` | Job | création, changement d'état, progression (≤ 10/s par job), fin |
| `log` | `{job: str, start: int, lines: [str]}` | nouvelles lignes, regroupées (≤ 10/s par job) ; `start` = numéro de la première |
| `generations` | `{}` | après une opération privilégiée : relire `/api/generations` |
| `resync` | `{}` | le client a trop de retard : relire tout l'état |

Commentaire `: ping` toutes les 15 s. `Last-Event-ID` n'est pas rejoué : à chaque (re)connexion, le client relit l'état par l'API REST (`/api/status`, `/api/repos`, `/api/jobs`, puis `/api/jobs/{id}?since=N` pour un journal affiché).

## Tableau de bord : interface web

SPA Nuxt 4 dans `dashboard/` : `ssr: false`, `nuxt generate` → `.output/public`, packagée par `nix/dashboard.nix` (`stdenvNoCC` + `fetchPnpmDeps` à empreinte fixe + `pnpmConfigHook` ; la construction lance aussi `vitest` et `nuxt typecheck`) et exposée en `packages.<system>.nixos-flakes-dashboard` et `checks.<system>.dashboard`. Pile : TypeScript strict, Tailwind CSS v4, Reka UI (primitives accessibles : dialogues, menus, infobulles, notifications, cases à cocher, boutons radio), icônes Lucide compilées dans le bundle (`unplugin-icons`), police IBM Plex Sans Variable auto-hébergée (sous-ensemble latin). Ni Nuxt UI, ni bibliothèque de graphiques, ni Pinia.

```
dashboard/
  nuxt.config.ts           SPA statique, aucune ressource externe ; relais /api en développement
  dev-proxy.ts             `pnpm dev` : /api → démon (port et jeton de dashboard.json)
  modules/csp.ts           déplace le <script> de configuration en ligne de Nuxt dans /nuxt-config.js
  public/                  theme.js (thème choisi, appliqué avant le rendu), favicon.svg
  app/assets/main.css      jetons clair/sombre, échelle typographique, composants de base
  app/utils/               types de l'API, client HTTP, réducteur SSE, journal borné, résumé d'échec, mise en forme
  app/composables/         useLive (état vivant), useActions, useDialogs, useTheme, useShortcuts, useCommands…
  app/components/          primitives (UiDialog, UiTip, Badge, ProgressBar…) et blocs (LogView, CommandPalette…)
  app/pages/               index, depots/[id], jobs/[id], generations, paquets, reglages
  tests/                   vitest
```

**État vivant** (`useLive`, sans Pinia) : un seul `EventSource('/api/events')`. À l'ouverture et sur `resync`, relecture de `/api/status`, `/api/repos` et `/api/jobs` ; `job` et `status` sont appliqués par un réducteur pur (`utils/live.ts`, testé) qui tient aussi la liste des jobs actifs et le job de chaque dépôt ; `repos` et `generations` incrémentent des compteurs que les vues surveillent pour relire. Coupure : sonde `GET /api/status` (401 → page « Session expirée — relancez nixos-flakes open » ; erreur réseau → bandeau « Le démon ne répond pas »), puis reconnexion après 1 s, 2 s, 4 s… (30 s au plus). `auto_upgrade` (prochaine exécution du minuteur) est relu chaque minute.

**Journal d'un job** (`LogView`, `utils/logring.ts`) : `GET /api/jobs/{id}?since=0`, puis les événements `log` ; une tranche qui commence après la dernière ligne connue déclenche une relecture `?since=N`, de même qu'une reconnexion du flux. 5000 lignes gardées, 2000 affichées (le reste se télécharge : `GET /api/jobs/{id}/log`). Défilement automatique suspendu dès qu'on remonte (« Suivre », touche `F`). En échec, `utils/failure.ts` extrait les lignes `error:` et reconnaît les causes fréquentes (paquet non sûr → `permittedInsecurePackages`, licence non libre, paquet cassé, empreinte, option inconnue, limite GitHub → réglages, disque plein → nettoyage, réseau, autorisation refusée, construction en échec).

**Requêtes** : même origine, cookie de session ; les requêtes modifiantes portent toujours `Content-Type: application/json` et un corps JSON (`{}` au besoin) ; les erreurs `{error, piste}` sont affichées telles quelles (un corps non JSON, par exemple un rejet 422 d'axum, est montré en texte).

**Interface** : barre latérale (tiroir sous 1024 px), palette de commandes `Ctrl/⌘K`, raccourcis (`?`, `V` vérifier, `G` puis `O`/`D`/`J`/`G`/`P`/`R`, `/` recherche de paquets), thème système avec choix manuel (`localStorage`, appliqué par `/theme.js`), `prefers-reduced-motion` respecté. Couleurs d'état identiques à l'icône d'état : vert à jour, orange mises à jour, rouge erreur.

## Tests

- **Rust** : tests unitaires de chaque module (dépôts temporaires, exécutants simulés) et tests de la CLI (`crates/nixos-flakes/tests/`) ; `checks.<system>.{tests,clippy,rustfmt,build}`.
- **Tableau de bord** : vitest et `nuxt typecheck` pendant la construction (`checks.<system>.dashboard`).
- **Module** : `checks.<system>.nixos-module-eval` évalue le module avec plusieurs variantes d'options (sans construire de système) ; `checks.<system>.nixfmt`.
- **Machine virtuelle** : `checks.x86_64-linux.vm` (`nix build .#checks.x86_64-linux.vm -L`, KVM requis, environ 1 min de script et 2 à 3 min au total hors construction des paquets). Fichiers `nix/vm-test.nix` (machine) et `nix/vm-test.py` (script). Machine : module avec `enable`, `user = "alice"`, `interval = "daily"`, `systemRepo.owner = "alice"`, sans session graphique ; le gestionnaire systemd d'alice tourne par `linger` et le démon comme la mise à niveau sont lancés comme de vrais services utilisateur (`systemctl --user start`), les autres commandes en alice par `runuser` (hors session). Vérifie dans l'ordre :
  1. polkit actif, politique installée avec le bon `exec.path`, règle et `/etc/nixos-flakes/config.toml` (`system_repo`, `helper`, `dashboard_port`) ;
  2. l'assistant refuse un appelant non root (code 1) et tout argv invalide (code 2) ;
  3. pkexec depuis un service utilisateur transitoire d'alice (`systemd-run --user`, stdin nul) : `rollback`, `apply test`, `switch-to`, `clean` refusés (127, rien n'est lancé) ; `'apply switch'` en un seul argument passe polkit (même `command_line`) mais l'assistant le refuse (code 2) ; `apply switch` autorisé sans mot de passe et appliqué ;
  4. assistant en root : `switch-to`, `rollback`, `switch-to` inexistant (échec), `clean older-than` (générations datées de 2000 : seule la spécialisation est supprimée, jamais l'active ni celle du démarrage), `clean keep` sans rien à supprimer ;
  5. le service utilisateur réel `nixos-flakes-upgrade` (celui du minuteur) : verrou modifié par `nix flake update` en alice puis `apply switch` par pkexec, `upgrade.json` = `applied` ;
  6. démon (service utilisateur réel) : `dashboard.json` 0600, `/api/status` (200 avec le jeton, 401 sans, 421 avec un mauvais `Host`), `/auth` (303, cookie `HttpOnly; SameSite=Strict`), requête modifiante avec cookie sans `Origin` ou avec un `Origin` étranger (403), avec le bon `Origin` (200), SPA (`index.html`, repli des routes du client, `_nuxt/*.js` immuable, `_nuxt` absent → 404), job `apply` du démon (pkexec lancé par le démon) ;
  7. `nixos-flakes generations --json` et `doctor` (aucun ✗) ;
  8. minuteur utilisateur `OnCalendar=daily`, `Persistent=true`, activé et actif.

  Compromis : la machine est hors ligne et ne peut pas évaluer nixpkgs dans le test. Les deux systèmes sont construits avec la machine : le système démarré (marqueur `/etc/nixos-flakes-marker` = A) et sa spécialisation (B). Le dépôt `/etc/nixos` est un flake sans nixpkgs dont `nixosConfigurations.machine…toplevel` est une enveloppe triviale (liens vers les fichiers de la spécialisation, constructeur `/run/current-system/sw/bin/bash`, d'où `nix.settings.sandbox = false`) ; son `switch-to-configuration` active la spécialisation. Un input `path:/srv/marker-src` (`flake = false`) permet de changer le verrou. Le chargeur de démarrage est désactivé (démarrage direct sur le noyau). Non couverts : l'évaluation et la construction d'une vraie configuration nixpkgs par `apply`, l'icône d'état (pas d'hôte StatusNotifier), les notifications de bureau (pas de serveur de notifications), l'ouverture du navigateur, l'authentification interactive (pas d'agent polkit : seul le refus est vérifié), le réseau (inputs distants, recherche de paquets, `sync`/`push`).

## Modules NixOS

Un module NixOS n'est pas un programme : c'est un fichier de configuration réutilisable qui déclare des options (`services.…`) et les traduit en services systemd, paquets installés, etc. Chaque outil a le sien, exposé par le flake sous `nixosModules.<outil>` : `nixos-flakes` (ci-dessous) et `image-downloader-visible` (extension Firefox). Il n'y a pas de module `default`, pour rester explicite.

### nixosModules.nixos-flakes

Options à plat sous `services.nixos-flakes` :

- `enable` : démon + icône d'état (service utilisateur `nixos-flakes-daemon`, lié à `graphical-session.target`, restreint à `user` par `ConditionUser` s'il est défini) ; PATH git, nix, libnotify, xdg-utils, systemd ;
- `dashboard.port` (port, défaut 7319) : écrit `dashboard_port` dans `/etc/nixos-flakes/config.toml` ; `dashboard.package` (défaut : `packages.<system>.nixos-flakes-dashboard` du flake) : SPA construite, exportée dans `NIXOS_FLAKES_DASHBOARD_DIR` pour le démon (`null` : page « non installé », API disponible). L'enveloppe de la CLI pose aussi `NIXOS_FLAKES_DASHBOARD_DIR` par défaut (`--set-default`) sur la SPA du même flake, pour `nix run` ;
- `applyMode` (`"switch"` par défaut, ou `"boot"`) : mode d'application de la mise à niveau automatique, écrit dans `config.toml` (`apply_mode`) et seul `apply <mode>` est autorisé par la règle polkit ;
- `interval` (`null` par défaut) : si défini (`OnCalendar`), active le **minuteur utilisateur** `nixos-flakes-upgrade` (`Persistent=true`, `wantedBy = timers.target`) et son service oneshot (`nixos-flakes upgrade --notify`, `ConditionUser = user`, PATH git/nix/libnotify, jeton, `Nice`/IO idle, `restartIfChanged = false`), plus la règle polkit de `apply switch` pour `user` ; exige `user` (assertion). Plus de service root ni de `StateDirectory` : l'état est dans `$XDG_STATE_HOME/nixos-flakes/upgrade.json` ;
- `flakePath` (défaut `/etc/nixos` ; peut être n'importe où, y compris dans le dossier personnel de `user` ; écrit dans `/etc/nixos-flakes/config.toml`), `flakeAttr` (`null` : nom d'hôte ; écrit dans ce fichier), `user` (utilisateur du démon et de la mise à niveau automatique) ; ce fichier porte aussi `helper = "<paquet>/libexec/nixos-flakes-helper"` et `dashboard_port` ; `enable` ou `interval` activent `security.polkit.enable` et `security.polkit.enablePkexecWrapper` (enveloppe setuid `/run/wrappers/bin/pkexec`, plus installée par défaut depuis NixOS 26.11 ; option posée seulement si elle existe) et mettent le paquet dans `environment.systemPackages` (lien de sa politique polkit) ;
- `gui.enable` et `guiPackage` : obsolètes et ignorées (avertissement explicite à l'évaluation, jamais bloquant), le tableau de bord est servi par le démon ;
- `systemRepo.{owner,path}` (`path` suit `flakePath` par défaut ; aucune ACL n'est posée quand `path` est dans le dossier personnel de `owner`, `safe.directory` l'est dès que `owner` ou `user` est défini), `githubTokenFile`. La règle tmpfiles `A+` pose aussi le masque (`m::rwX`, et `d:m::rwX` par défaut) : sans lui, un masque `r-x` rendrait l'ACL nommée inopérante et empêcherait de créer des fichiers à la racine du dépôt.

Alias avec avertissement : `services.nixos-auto-upgrade-custom.interval` et `services.nixos-flakes.autoUpgrade.{interval,flakePath,user}` sont renommés vers `interval`, `flakePath`, `user`. Les anciens `…enable` sont acceptés avec un avertissement : `true` sans `interval` vaut `interval = "daily"`. Pas d'alias pour l'ancien `gui.tray`.
