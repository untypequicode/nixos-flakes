# Architecture

`nixos-flakes` est un recueil d'outils Nix/NixOS écrits en Rust. Le vocabulaire est défini dans [`GLOSSARY.md`](../GLOSSARY.md) : l'utiliser tel quel dans le code, les messages et l'UI (français).

## Disposition

```
Cargo.toml                    workspace (members = crates/*)
crates/
  nixos-flakes-core/          lib : toute la logique (synchrone, sans async ; sous-module `nixconf` : édition des Fichiers de config Nix)
  nixos-flakes/               bin `nixos-flakes` : CLI (clap) + sous-commande `daemon` (tokio, zbus, ksni) ;
                              bin `nixos-flakes-helper` : assistant privilégié (std + libc, installé dans libexec)
  <futur-outil>/              un crate par nouvel outil
pkgs/<outil>/                  outils non-Rust (ex. extension Firefox), packagés à la main via nix/extensions.nix
modules/                      modules NixOS : un fichier et un nom `nixosModules.<outil>` par outil (pas de module « default »)
nix/                          packaging (auto-découverte des crates)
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
}
pub enum Role { System, Tracked, Detected, Ignored }
```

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
`repo` est le dépôt que l'assistant privilégié applique (`helper::system_target()`). Sauvegarde `flake.lock` en mémoire, `update` en utilisateur, puis `helper::run(apply switch)` si changement. `done rolled_back` (l'assistant a déjà réactivé la génération précédente) donne `RolledBack` ; `done failed`, `done cancelled` ou une erreur (autorisation refusée…) donnent une erreur. Dans tous les cas d'échec, le `flake.lock` d'origine est restauré côté utilisateur. Plus de retour arrière côté utilisateur : l'assistant le fait lui-même.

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
Verbes (`Verb`, `parse_args`), protocole (`Marker`, `parse_line`, `sanitize_line`), résolution du dépôt (`resolve_target`) et client (`run`). Voir « Assistant privilégié » plus bas.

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
```

### `daemon` (contrat démon / mise à niveau automatique / clients)
Constantes, types et mandataire D-Bus partagés (le démon lui-même est dans `crates/nixos-flakes/src/daemon/`). Voir « Démon » plus bas.
```rust
pub const BUS_NAME: &str;      // "io.github.untypequicode.NixosFlakes"
pub const OBJECT_PATH: &str;   // "/io/github/untypequicode/NixosFlakes"
pub const INTERFACE: &str;     // "io.github.untypequicode.NixosFlakes.Daemon"
pub fn status_file_path() -> Option<PathBuf>;   // `NIXOS_FLAKES_STATUS_FILE`, sinon $XDG_STATE_HOME (ou ~/.local/state)/nixos-flakes/upgrade.json
pub struct UpgradeRecord { outcome: UpgradeOutcomeKind, finished_at: i64, message: String }
pub fn write_upgrade_record(path, &UpgradeRecord) -> Result<()>;   // atomique, mode 0644
pub fn read_upgrade_record(path) -> Option<UpgradeRecord>;
pub struct DaemonStatus { state: StateKind, updates: u32, message: Option<String>,
                          checked_at: Option<i64>, checking: bool, upgrade: Option<UpgradeRecord> }
impl DaemonStatus { fn combine(..) -> Self; fn to_json(&self) -> String; fn from_json(&str) -> Result<Self> }
#[zbus::proxy] trait Daemon { get_status(), check_now(), signal status_changed }   // DaemonProxy (async)
```

### `icon`
Rendu procédural du flocon coloré de la zone de notification (`flake_rgba`, `flake_argb`), utilisé par le démon.

## CLI `nixos-flakes`

```
nixos-flakes list [--all]                 dépôts (suivis par défaut ; --all = + détectés)
nixos-flakes scan                         met à jour le cache des dépôts détectés
nixos-flakes check [PATH] [--waybar]      défaut: dépôt système
nixos-flakes update [PATH] [--commit]     défaut: dépôt système
nixos-flakes apply [--mode switch|boot|test] [-y] [--sudo]   application du dépôt système (assistant privilégié)
nixos-flakes rollback [-y] [--sudo]       génération précédant l'active
nixos-flakes generations [--json]         générations du système
nixos-flakes switch-to N [-y] [--sudo]    active la génération N
nixos-flakes clean (--keep N | --older-than J) [-y] [--sudo]   nettoyage (aperçu, confirmation, puis assistant)
nixos-flakes upgrade [--notify] [--sudo] [-y]   mise à niveau automatique (utilisée par le minuteur utilisateur)
nixos-flakes sync [PATH] [--check]       fetch, avance/retard, puis pull --ff-only (--check : sans pull)
nixos-flakes track|untrack|ignore PATH    gestion des rôles
nixos-flakes set-system PATH [--attr NOM]   dépôt système (chemin relatif, ~, lien symbolique, espaces acceptés) et configuration nixosConfigurations.NOM
nixos-flakes daemon                     démon de session (voir plus bas)
```
Codes de sortie : 0 ok, 1 erreur, 2 usage, 3 annulé, 4 dépôt occupé, 5 délai, 10 mises à jour (`check --exit-code`). `check --waybar` sort toujours 0 avec un JSON.

## Démon `nixos-flakes daemon`

Processus unique de fond de la session (service utilisateur systemd lié à `graphical-session.target`). Il :

- héberge l'icône d'état (`ksni`, StatusNotifierItem) : flocon vert (à jour ou inconnu), orange (mises à jour), rouge (erreur) ; menu : ligne d'état, « Vérifier maintenant » ; aucun « Quitter » ;
- vérifie le dépôt système et les dépôts suivis au démarrage, puis toutes les `check_interval_minutes` du `config.toml` (0 = jamais en périodique), à la demande, et dès que le fichier d'état de la mise à niveau change ;
- envoie une notification de bureau (`notify-send`, `core::notify`) quand une vérification révèle des mises à jour jamais signalées depuis son démarrage (la première vérification signale tout ce qui est en attente) ;
- surveille ce fichier d'état (sondage toutes les 5 s) : `nixos-flakes upgrade` (minuteur utilisateur) y écrit une `UpgradeRecord` (`outcome` : `up_to_date`, `applied`, `rolled_back`, `failed`). Une dernière mise à niveau en échec place l'état global en erreur jusqu'à la suivante ;
- garantit l'instance unique en réclamant sans file d'attente le nom de bus de session ci-dessous ; un second démon affiche un message et quitte avec le code 0.

### Interface D-Bus (bus de session)

| Élément | Valeur |
|---|---|
| Nom de bus | `io.github.untypequicode.NixosFlakes` |
| Chemin d'objet | `/io/github/untypequicode/NixosFlakes` |
| Interface | `io.github.untypequicode.NixosFlakes.Daemon` |
| Méthode `GetStatus() -> s` | état courant, JSON de `DaemonStatus` |
| Méthode `CheckNow() -> ()` | demande une vérification immédiate, retourne sans l'attendre (le résultat arrive par `StatusChanged`) |
| Signal `StatusChanged(s status)` | émis à chaque changement d'état (y compris `checking` qui passe à vrai puis faux) ; JSON de `DaemonStatus` |

JSON de `DaemonStatus` : `state` (`unknown`, `up_to_date`, `updates` ou `error`), `updates` (nombre d'inputs), `message` (détail d'erreur ou `null`), `checked_at` (Unix, secondes, ou `null`), `checking` (booléen), `upgrade` (`UpgradeRecord` : `outcome`, `finished_at`, `message`, ou `null`). Les clients Rust utilisent `nixos_flakes_core::daemon::DaemonProxy` ; si le nom de bus n'a pas de propriétaire, le démon n'est pas lancé.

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

**Polkit** : le paquet installe `share/polkit-1/actions/io.github.untypequicode.nixos-flakes.policy`, générée avec le vrai chemin de l'assistant dans `org.freedesktop.policykit.exec.path` (pkexec compare cette annotation au chemin réel du programme). Action `io.github.untypequicode.nixos-flakes.helper` : `allow_any=no`, `allow_inactive=no`, `allow_active=auth_admin_keep`. Quand `interval` est défini, le module ajoute une règle qui renvoie `YES` seulement si l'action est la nôtre, `subject.user == user`, `program == <assistant>` et `command_line == "<assistant> apply switch"`. Format vérifié dans les sources de pkexec (polkit 127, `src/programs/pkexec.c`) : `program` = `realpath` du programme, `command_line` = `g_strjoinv(" ", argv)` où `argv[0]` est le chemin tel que passé à pkexec (absolu ici, celui de `config.toml`, identique à celui de la règle). pkexec prévient que `command_line` n'est pas fiable pour la sécurité (jointure par espaces ambiguë) : la règle s'appuie donc aussi sur `program`, et l'assistant refuse tout autre découpage (`["apply switch"]`, arguments en trop…). Tout le reste retombe sur `auth_admin_keep`.

Limite assumée : le dépôt système est modifiable par son propriétaire, et `apply switch` sans mot de passe applique ce qu'il contient ; la règle n'est donc posée que pour `user`, qui contrôle déjà ce dépôt.

## Tableau de bord

Le tableau de bord web remplace l'ancienne GUI iced (supprimée), en cours : voir `docs/adr/`.

## Modules NixOS

Un module NixOS n'est pas un programme : c'est un fichier de configuration réutilisable qui déclare des options (`services.…`) et les traduit en services systemd, paquets installés, etc. Chaque outil a le sien, exposé par le flake sous `nixosModules.<outil>` : `nixos-flakes` (ci-dessous) et `image-downloader-visible` (extension Firefox). Il n'y a pas de module `default`, pour rester explicite.

### nixosModules.nixos-flakes

Options à plat sous `services.nixos-flakes` :

- `enable` : démon + icône d'état (service utilisateur `nixos-flakes-daemon`, lié à `graphical-session.target`, restreint à `user` par `ConditionUser` s'il est défini) ;
- `interval` (`null` par défaut) : si défini (`OnCalendar`), active le **minuteur utilisateur** `nixos-flakes-upgrade` (`Persistent=true`, `wantedBy = timers.target`) et son service oneshot (`nixos-flakes upgrade --notify`, `ConditionUser = user`, PATH git/nix/libnotify, jeton, `Nice`/IO idle, `restartIfChanged = false`), plus la règle polkit de `apply switch` pour `user` ; exige `user` (assertion). Plus de service root ni de `StateDirectory` : l'état est dans `$XDG_STATE_HOME/nixos-flakes/upgrade.json` ;
- `flakePath` (défaut `/etc/nixos` ; peut être n'importe où, y compris dans le dossier personnel de `user` ; écrit dans `/etc/nixos-flakes/config.toml`), `flakeAttr` (`null` : nom d'hôte ; écrit dans ce fichier), `user` (utilisateur du démon et de la mise à niveau automatique) ; ce fichier porte aussi `helper = "<paquet>/libexec/nixos-flakes-helper"` ; `enable` ou `interval` activent `security.polkit.enable` et mettent le paquet dans `environment.systemPackages` (lien de sa politique polkit) ;
- `gui.enable` et `guiPackage` : supprimées (`mkRemovedOptionModule`), le tableau de bord sera inclus dans le démon ;
- `systemRepo.{owner,path}` (`path` suit `flakePath` par défaut ; aucune ACL n'est posée quand `path` est dans le dossier personnel de `owner`, `safe.directory` l'est dès que `owner` ou `user` est défini), `githubTokenFile`. La règle tmpfiles `A+` pose aussi le masque (`m::rwX`, et `d:m::rwX` par défaut) : sans lui, un masque `r-x` rendrait l'ACL nommée inopérante et empêcherait de créer des fichiers à la racine du dépôt.

Alias avec avertissement : `services.nixos-auto-upgrade-custom.interval` et `services.nixos-flakes.autoUpgrade.{interval,flakePath,user}` sont renommés vers `interval`, `flakePath`, `user`. Les anciens `…enable` sont acceptés avec un avertissement : `true` sans `interval` vaut `interval = "daily"`. Pas d'alias pour l'ancien `gui.tray`.
