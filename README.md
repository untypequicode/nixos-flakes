# nixos-flakes

Recueil d'outils Nix/NixOS écrits en Rust. Le premier outil gère les **flakes de la machine** : il repère tous les dépôts flake, te laisse choisir ceux que tu maintiens, les met à jour, propose les commits git au bon moment et applique la configuration système.

| Outil | Binaire | Rôle |
| --- | --- | --- |
| CLI | `nixos-flakes` | Vérifier, mettre à jour, appliquer, mise à niveau automatique, démon, diagnostic, sortie Waybar |
| Extension Firefox/Zen | `firefox-image-downloader-visible` | Liste et télécharge les images/vidéos visibles à l'écran (voir [la section dédiée](#extension-firefoxzen--image-downloader-visible)) |

D'autres outils viendront dans `crates/` : tout crate binaire est automatiquement exposé par le flake (voir [Ajouter un outil](#ajouter-un-outil)).

Vocabulaire : [GLOSSARY.md](GLOSSARY.md). Conception : [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Concepts

- **Dépôt détecté** : un dossier avec un `flake.nix` trouvé par le scan. Il n'est **jamais touché** tant que tu ne l'as pas choisi.
- **Dépôt suivi** : un dépôt que tu as choisi de maintenir.
- **Dépôt système** : le dépôt suivi qui décrit ta machine. Il n'est pas forcément `/etc/nixos` (voir [Emplacement de la configuration NixOS](#emplacement-de-la-configuration-nixos)). Seul lui peut être appliqué au système.
- **Ignoré** : masqué définitivement de la liste.

La configuration est dans `~/.config/nixos-flakes/config.toml` (racines de scan, profondeur, rôles, fréquence de vérification).

## Essayer sans installer

```bash
nix run github:untypequicode/nixos-flakes -- list --all        # l'app par défaut est la CLI
```

## CLI

```text
nixos-flakes list [--all] [--check] [--json]   dépôts suivis (--all : + détectés)
nixos-flakes scan [--json]                     dépôts détectés sous les racines de scan
nixos-flakes check [PATH] [--waybar] [--exit-code] [--local]   mises à jour disponibles (sans rien modifier)
nixos-flakes update [PATH] [--commit] [--input NOM] [--dry-run] [--local]   nix flake update (+ commit de flake.lock seul)
nixos-flakes apply [--mode switch|boot|test] [-y] [--sudo]   application du dépôt système (assistant privilégié)
nixos-flakes rollback [-y] [--sudo]            retour à la génération précédant l'active
nixos-flakes generations [--json]              générations du système (date, NixOS, noyau, active, démarrage)
nixos-flakes switch-to N [-y] [--sudo]         active la génération N
nixos-flakes clean (--keep N | --older-than J) [-y] [--sudo]   nettoyage des générations et du store
nixos-flakes upgrade [--notify] [--sudo] [-y]  mise à jour + application ; flake.lock restauré si échec
nixos-flakes sync [PATH] [--check]             git fetch, avance/retard, puis pull --ff-only (--check : sans pull)
nixos-flakes status [PATH] [--json]            résumé : dépôts, git, mises à jour connues, démon, dernière mise à niveau
nixos-flakes doctor                            diagnostic de l'installation (✓ / ⚠ / ✗ + piste de correction)
nixos-flakes open [--job ID | --page CHEMIN]  ouvre le tableau de bord dans le navigateur (démarre le démon si besoin)
nixos-flakes daemon                            démon de session : icône d'état, jobs, tableau de bord, vérifications (instance unique)
nixos-flakes completions SHELL                 script de complétion (bash, zsh, fish, elvish, powershell)
nixos-flakes track|untrack|ignore PATH         gérer les rôles
nixos-flakes set-system PATH [--attr NOM]      définir le dépôt système
```

`PATH` vaut par défaut le dépôt système. `apply`, `rollback`, `switch-to`, `clean` et `upgrade` appliquent toujours le dépôt système de la machine (`services.nixos-flakes.flakePath`) : ils passent par l'assistant privilégié, lancé avec `pkexec` (ou `sudo` avec `--sudo`), qui ne reçoit qu'un verbe et retrouve lui-même le dépôt. `clean` ne supprime jamais la génération active ni celle du démarrage, et montre la liste avant de demander confirmation. Options globales : `--config FICHIER` (autre fichier de configuration) et `-q`/`--quiet` (n'affiche que les résultats et les erreurs). La couleur est automatique (terminal ; `NO_COLOR` et `TERM=dumb` respectés). Les erreurs s'affichent en `erreur : …` suivi d'une `piste : …`.

- `--json` (`list`, `scan`, `status`) : sortie pour les scripts ; le schéma de `status --json` est stable.
- `--dry-run` : montre ce qui changerait sans rien écrire (`update`, `pkg add|remove|move`).
- `--yes`/`-y` : pas de confirmation (`apply`, `rollback`, `switch-to`, `clean`, `upgrade`, `pkg`) ; la question `[o/N]` n'est de toute façon posée que sur un terminal.
- `--exit-code` (`check`) : sort avec le code 10 s'il y a des mises à jour.
- `--attr NOM` : applique `nixosConfigurations.NOM` (défaut : l'attribut enregistré, sinon le nom d'hôte).
- `--local` (`check`, `update`, `apply`, `rollback`, `switch-to`, `clean`, `upgrade`) : exécute l'opération dans la CLI. Sans cette option, si le démon tourne, l'opération lui est confiée : elle apparaît dans le tableau de bord, la CLI affiche son journal au fil de l'eau et sort avec son code ; Ctrl-C détache la CLI sans interrompre l'opération. `--sudo` implique `--local`.

Codes de sortie :

| Code | Sens |
| --- | --- |
| 0 | succès |
| 1 | erreur (`doctor` : au moins un ✗) |
| 2 | usage incorrect |
| 3 | annulé par l'utilisateur |
| 4 | dépôt occupé (une autre opération est en cours dessus) |
| 5 | délai dépassé |
| 10 | `check --exit-code` : des mises à jour sont disponibles |

Les complétions bash, zsh et fish sont installées par le paquet ; pour un autre interpréteur : `nixos-flakes completions SHELL`.

### Paquets déclarés (`pkg`)

```text
nixos-flakes pkg search REQUÊTE [--limit N]      cherche dans nixpkgs (search.nixos.org, puis nix search, puis cache hors ligne)
nixos-flakes pkg list [--repo CHEMIN]            Fichiers de config, Emplacements (lecture seule signalés) et paquets déclarés
nixos-flakes pkg add NOM --file F --location ID  déclare un paquet
nixos-flakes pkg remove NOM --file F --location ID
nixos-flakes pkg move NOM --from F:ID --to F:ID
```

Les commandes qui modifient affichent le diff, valident le Nix puis demandent confirmation (`--yes` pour passer, `--dry-run` pour ne rien écrire). `--repo` remplace le dépôt système. Si le dossier n'est pas modifiable, l'écriture passe par `pkexec` (ou `sudo` avec `--sudo`). Rien n'est appliqué : lance ensuite `nixos-flakes apply`. Les résultats de recherche sont gardés dans `~/.cache/nixos-flakes/search/`.

### Mise à jour sélective

Un dépôt flake peut déclarer plusieurs inputs ; tu peux n'en mettre à jour qu'une partie.

- **CLI** : `nixos-flakes update [PATH] --input NOM`, répétable pour plusieurs inputs (`--input nixpkgs --input home-manager`).

### Waybar

```jsonc
"custom/flakes": {
  "exec": "nixos-flakes check --waybar",
  "return-type": "json",
  "interval": 3600
}
```

Classes CSS : `uptodate`, `outdated` (texte `❆ N`), `error`.

## Tableau de bord

Le tableau de bord web remplace l'ancienne GUI (iced, supprimée). Il est servi par le démon sur `http://127.0.0.1:7319` (jamais sur le réseau) et s'ouvre dans ton navigateur :

- `nixos-flakes open` (démarre le démon si besoin), `nixos-flakes open --job ID` pour suivre une opération, `--page /generations` pour une page précise ;
- l'entrée « Gestion des flakes » du menu des applications ;
- un clic gauche sur l'icône d'état, ou le bouton « Ouvrir » des notifications de fin d'opération.

Chaque démarrage du démon crée un jeton aléatoire (`$XDG_RUNTIME_DIR/nixos-flakes/dashboard.json`, lisible par toi seul) ; le lien d'ouverture l'échange contre un cookie de session. Après un redémarrage du démon, rouvre le tableau de bord par l'un des moyens ci-dessus. Le navigateur utilisé est `xdg-open`, ou la commande `browser_command` des réglages (par exemple `firefox --new-window`). Le port se règle avec `services.nixos-flakes.dashboard.port` ou `dashboard_port` dans `~/.config/nixos-flakes/config.toml` (redémarrer le démon ensuite) ; s'il est déjà pris, le démon continue sans tableau de bord et `nixos-flakes doctor` le signale.

Les opérations longues (vérification, mise à jour, application, mise à niveau, retour arrière, nettoyage, édition des paquets…) sont des **jobs** du démon : une seule à la fois par dépôt, les opérations privilégiées l'une après l'autre ; elles continuent si le navigateur est fermé. Leurs journaux complets sont gardés dans `~/.local/state/nixos-flakes/jobs/` (50 derniers). L'API (REST + SSE) est décrite dans [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

Pages : **Vue d'ensemble** (état, inputs en attente, dépôt système, mise à niveau automatique avec sa prochaine exécution et « Suspendre » / « Reprendre », actions Vérifier, Mettre à jour, Synchroniser, Mettre à niveau, Appliquer en switch / boot / test), **Dépôts** (Système, Suivis, Détectés, Ignorés ; inputs à sélectionner pour une mise à jour partielle, état git, commit, envoi, synchronisation avec ses raisons de refus), **Jobs** (progression, journal vivant, annulation, résumé des échecs nix avec la correction à appliquer, par exemple `permittedInsecurePackages`), **Générations** (passer à une génération, revenir à la précédente, comparer deux générations, nettoyage avec aperçu), **Paquets** (recherche nixpkgs, ajout, retrait et déplacement avec aperçu du diff) et **Réglages** (racines de scan, intervalle, port, navigateur, thème, jeton GitHub). Clavier : `Ctrl+K` (palette de commandes), `?` (raccourcis), `G` puis une lettre pour changer de page. Le thème suit le système, avec un choix manuel dans les réglages.

Le module NixOS installe la SPA par défaut (`services.nixos-flakes.dashboard.package`) ; avec `dashboard.package = null`, le démon affiche une page « Tableau de bord non installé » et la CLI fonctionne normalement. Le paquet `nixos-flakes` pointe aussi vers elle, si bien que `nix run .#nixos-flakes -- daemon` la sert. Développement de l'interface : [dashboard/README.md](dashboard/README.md).

### Jeton GitHub

Un jeton GitHub relève la limite de requêtes de GitHub pour les mises à jour des dépôts. Tu peux le saisir dans **Réglages** :

- stocké dans `~/.config/nixos-flakes/github-token`, en `0600` (lisible par toi seul) ;
- passé à `nix` via la variable `NIX_CONFIG` ;
- jamais transmis à `pkexec` : l'application du système ne le reçoit pas.

Si ta configuration NixOS gère déjà un fichier de jeton, indique son chemin sans jamais écrire le jeton dans la configuration Nix :

```nix
services.nixos-flakes.githubTokenFile = "/run/secrets/github-token";
```

Le fichier peut contenir le jeton seul, `github.com=JETON` ou `access-tokens = github.com=JETON`. Réglages affiche alors « Jeton configuré par la configuration Nix » et la saisie est désactivée. Sans cette option, le jeton se saisit dans l'interface.

Un script NixOS peut aussi écrire le jeton dans `/etc/nix/access-tokens.conf`, au format `extra-access-tokens = github.com=JETON` (mode `600`, propriétaire root) : l'outil le reconnaît. Mais un `nix` lancé par ton utilisateur ne peut pas lire un fichier réservé à root. Pour le rendre lisible, passe-le en `640` avec un groupe accessible, par exemple avec `install -m 640 -g users`, ou enregistre un jeton dans **Réglages**.

Ordre de priorité : `githubTokenFile` (configuration Nix) > jeton saisi dans l'interface > `/etc/nix/access-tokens.conf`.

### Zone de notification (icône du démon)

L'icône utilise le standard StatusNotifierItem, sans code propre à un bureau. Il faut un hôte qui l'affiche :

- **KDE Plasma** : natif, rien à ajouter ;
- **GNOME** : installer l'extension AppIndicator / KStatusNotifierItem ;
- **Hyprland, niri** et autres compositeurs : une barre avec hôte StatusNotifier, par exemple le module `tray` de Waybar.

Le service utilisateur `nixos-flakes-daemon` est lié à `graphical-session.target` : avec `niri-session` et `services.nixos-flakes.enable = true`, il démarre seul. Avec un simple `niri` lancé depuis un TTY ou un gestionnaire de connexion, le service ne démarre pas : ajoute dans `~/.config/niri/config.kdl`

```kdl
spawn-at-startup "nixos-flakes" "daemon"
```

Si l'icône n'apparaît pas au démarrage, vérifie que la barre tourne déjà et que son module `tray` est activé.

Un clic gauche ouvre le tableau de bord. Le menu (sans « Quitter ») donne :

- la ligne d'état (« 3 mises à jour disponibles · vérifié il y a 12 min », ou l'opération en cours et son avancement) et la liste des inputs en attente ;
- Vérifier maintenant, Mettre à jour, Appliquer, Mettre à niveau (mise à jour puis application), Synchroniser ;
- Générations : les 5 plus récentes (active, démarrage), activer l'une d'elles, revenir à la précédente ;
- Ouvrir le tableau de bord, Ouvrir un terminal dans le dépôt système (`xdg-terminal-exec`, sinon `$TERMINAL`) ;
- avec `interval` : la prochaine mise à niveau automatique, et « Suspendre jusqu'à la prochaine session » / « Reprendre ».

Les actions grisées attendent la fin d'une opération en conflit (dépôt système occupé, ou opération privilégiée en cours).

## Installation sur NixOS

`flake.nix` de ta machine :

```nix
{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    nixos-flakes.url = "github:untypequicode/nixos-flakes";
    nixos-flakes.inputs.nixpkgs.follows = "nixpkgs";
  };

  outputs = { nixpkgs, nixos-flakes, ... }: {
    nixosConfigurations.mon-pc = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ./configuration.nix
        nixos-flakes.nixosModules.default   # alias de nixosModules.nixos-flakes
      ];
    };
  };
}
```

`configuration.nix` :

```nix
{
  services.nixos-flakes = {
    enable = true;               # démon de session : icône d'état, tableau de bord, opérations
    # dashboard.port = 7319;     # port du tableau de bord (127.0.0.1 seulement)
    user = "moi";                # utilisateur du démon et de la mise à niveau automatique (obligatoire avec interval)
    interval = "daily";          # optionnel : mise à niveau automatique (minuteur utilisateur) ; null = aucune
    flakePath = "/etc/nixos";    # chemin absolu du dépôt système (défaut : /etc/nixos)
    # flakeAttr = "mon-pc";      # nixosConfigurations.<nom> ; défaut : nom d'hôte
  };
}
```

Si la mise à jour ou le commit depuis le tableau de bord échoue avec `path '/etc/nixos' is not owned by current user` (le dépôt système appartient à root, et `nix` refuse qu'un autre utilisateur y écrive), ajoute dans `configuration.nix` :

```nix
{
  services.nixos-flakes.systemRepo.owner = "moi";
}
```

Cela accorde à `moi` la lecture et l'écriture sur `/etc/nixos` via une ACL (héritée par les nouveaux fichiers) et ajoute ce chemin exact à `safe.directory` de git. L'ACL fixe aussi le masque (`m::rwX`) : sans lui, un masque `r-x` hérité de `/etc` rendrait l'ACL inopérante et la création de fichiers (écriture de `flake.lock` par renommage) échouerait ; `nixos-flakes doctor` le signale. Le dépôt reste la propriété de root, et l'application du système passe toujours par l'assistant privilégié. Nécessite un système de fichiers avec ACL (ext4, btrfs, xfs…). `systemRepo.path` vaut par défaut `flakePath`.

Sans cette option, la vérification d'un `/etc/nixos` appartenant à root fonctionne quand même, sans reconstruction : seuls `flake.nix` et `flake.lock` sont copiés pour être évalués. Écrire le `flake.lock` (mise à jour) exige en revanche `services.nixos-flakes.systemRepo.owner`.

L'ancien nom `services.nixos-auto-upgrade-custom.{enable,interval}` et les anciennes options `services.nixos-flakes.autoUpgrade.*` fonctionnent encore (avertissement de renommage ; `enable = true` sans `interval` vaut `interval = "daily"`). `gui.tray` n'existe plus : l'icône est portée par le démon (`enable`).

### Mise à niveau automatique et droits système

La mise à niveau automatique est un **minuteur utilisateur** (`systemd --user`, `Persistent=true`, sans linger) : il lance `nixos-flakes upgrade --notify` dans la session de `user`. La mise à jour des verrous (`nix flake update`) tourne avec ton utilisateur ; seule l'application passe par l'**assistant privilégié** (`libexec/nixos-flakes-helper`, lancé par `pkexec`). Une règle polkit, posée seulement quand `interval` est défini, autorise sans mot de passe pour `user` uniquement la commande exacte `<assistant> apply <applyMode>` (`switch` par défaut ; `services.nixos-flakes.applyMode = "boot"` installe la nouvelle génération pour le prochain démarrage, sans rien changer pendant la session) ; tout le reste (`rollback`, `switch-to`, `clean`, `apply test`, l'autre mode d'application) demande le mot de passe administrateur (`auth_admin_keep`). La règle fonctionne sans session ni terminal, depuis le service du minuteur ou le démon (vérifié par le test `checks.x86_64-linux.vm`). Le module active aussi l'enveloppe setuid de pkexec (`security.polkit.enablePkexecWrapper`), qui n'est plus installée par défaut depuis NixOS 26.11. Si l'activation échoue, l'assistant remet lui-même le profil sur la génération précédente et la réactive ; la CLI restaure alors le `flake.lock` d'origine. Le minuteur ne commite rien.

Quand le démon tourne, `nixos-flakes upgrade` lui confie l'opération (job visible dans le tableau de bord, notification de fin envoyée par le démon) ; sinon elle s'exécute dans le service du minuteur. La mise à niveau ne s'exécute que lorsqu'une session est ouverte ; une exécution manquée est rattrapée à l'ouverture suivante. Son résultat est écrit dans `$XDG_STATE_HOME/nixos-flakes/upgrade.json` (défaut `~/.local/state/…`, ou `NIXOS_FLAKES_STATUS_FILE`), que le démon surveille.

**Migration depuis le service root** (`systemd.services.nixos-flakes-upgrade` n'existe plus) :

- `user` est désormais obligatoire avec `interval` (assertion explicite à la reconstruction) ;
- les inputs privés en `git+ssh` fonctionnent : la mise à jour utilise ton agent SSH (root n'a plus besoin d'accès à GitHub) ;
- le dépôt système doit être modifiable par son propriétaire : pour `/etc/nixos`, définis `systemRepo.owner` (ACL avec masque `m::rwX`) ; `nixos-flakes doctor` vérifie que tu peux y créer des fichiers ;
- l'ancien fichier d'état `/var/lib/nixos-flakes/status.json` n'est plus lu ni écrit (tu peux le supprimer) ;
- `upgrade` et `apply` ne prennent plus de chemin ni de `--attr` : ils appliquent `flakePath`/`flakeAttr` du module (`/etc/nixos-flakes/config.toml`).

## Emplacement de la configuration NixOS

Le dépôt système n'est pas forcément `/etc/nixos`. Ordre de résolution (le premier qui répond gagne) :

1. `system_repo` (et `system_attr`) dans `~/.config/nixos-flakes/config.toml` ;
2. la variable `NIXOS_FLAKES_SYSTEM_REPO` (attribut : `NIXOS_FLAKES_SYSTEM_ATTR`) ;
3. `/etc/nixos-flakes/config.toml`, écrit par le module NixOS à partir de `flakePath` et `flakeAttr` ;
4. `/etc/nixos`, seulement s'il contient un `flake.nix`.

Sans résultat, les commandes s'arrêtent avec une piste ; `nixos-flakes doctor` indique d'où vient le dépôt retenu. Trois façons de le définir :

```nix
# 1. Module NixOS (valable pour tous les utilisateurs et pour la mise à niveau automatique)
services.nixos-flakes = {
  enable = true;
  user = "moi";
  flakePath = "/home/moi/nixos-config";
  flakeAttr = "mon-pc";   # nixosConfigurations.mon-pc ; null = nom d'hôte
};
```

```bash
# 2. CLI (écrit dans ta configuration utilisateur, qui prime sur le module)
nixos-flakes set-system ~/nixos-config --attr mon-pc
```


Pour un dépôt dans le dossier personnel, le module adapte les droits : si `systemRepo.owner` est dans son dossier personnel, **aucune ACL n'est posée** (il en est déjà propriétaire) ; le dépôt est ajouté à `safe.directory` de git (chemin exact) dès que `owner` ou `user` est défini . La mise à niveau tournant en utilisateur, `flake.lock` et `.git` restent à leur propriétaire. `flakePath`, `systemRepo.path` et `githubTokenFile` doivent être des chemins absolus. Si le flake est dans un sous-dossier d'un dépôt git, ajoute aussi la racine du dépôt à `programs.git.config.safe.directory`.

## Robustesse

- **Délais** : chaque commande externe a un délai (30 min pour `nix`, 60 s pour les lectures git ; 15 min par cycle pour le démon), réglable avec `NIXOS_FLAKES_TIMEOUT_SECS`. Un dépassement sort avec le code 5. L'assistant privilégié n'a pas de délai : sa construction s'annule (ligne `cancel` sur son entrée), et l'activation tourne dans une unité `systemd-run` qui survit à la fin de la session.
- **Verrou par dépôt** : `update`, `apply` et `upgrade` ne tournent jamais en même temps sur un même dépôt ; la seconde opération sort avec le code 4 (après ~250 ms de nouvelles tentatives). Le verrou (`flock`) est pris sur le dossier du dépôt lui-même : aucun fichier n'est créé.
- **Écritures atomiques** : configuration, état du démon et `flake.lock` restauré sont écrits par fichier temporaire puis renommage ; une coupure ne laisse pas de fichier tronqué.
- **Démon** : arrêt propre sur SIGTERM/SIGINT (suppression de `dashboard.json`), icône relancée avec attente croissante (5 s à 5 min), configuration relue quand elle change, port occupé signalé sans arrêter le démon.
- **Annulation** : depuis le tableau de bord, une vérification, une mise à jour, une synchronisation ou la construction d'une application s'annulent sans risque (processus `nix`/`git` arrêtés, `flake.lock` restauré) ; une activation, un retour arrière ou un nettoyage vont toujours au bout.
- **Diagnostic** : `nixos-flakes doctor` vérifie les outils (dont pkexec setuid root), l'assistant privilégié et sa politique polkit, la configuration, le dépôt système (provenance, git, propriétaire — un dépôt d'un autre utilisateur où tu peux écrire, par exemple grâce à l'ACL de `systemRepo.owner`, est accepté —, écriture, `nixosConfigurations`), le jeton, le démon et la zone de notification.

## Développement

```bash
nix develop                         # cargo, clippy, rustfmt, nodejs, pnpm
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p nixos-flakes -- list --all
nix flake check                     # build + tests + clippy + rustfmt + nixfmt + nixos-module-eval
```

Organisation :

```text
crates/nixos-flakes-core/   logique partagée (config, scan, lock, git, nix, nixconf, upgrade…)
crates/nixos-flakes/        CLI, démon, assistant privilégié
dashboard/                  tableau de bord (Nuxt, SPA statique)
modules/nixos-flakes.nix    module NixOS
nix/                        packaging (auto-découverte des crates)
```

Sorties du flake : `packages` (un paquet par crate, `nixos-flakes-dashboard`, plus l'extension), `apps` (`nix run .` lance `nixos-flakes`), `overlays.default` (les outils et les paquets de l'extension), `nixosModules.default` (= `nixos-flakes`) et `nixosModules.image-downloader-visible`, `lib.mkImageDownloaderExtensionSettings`, `formatter` (nixfmt). `checks` : build, tests, clippy, rustfmt, `dashboard` (SPA, avec vitest et vue-tsc), `nixfmt`, `nixos-module-eval` (évalue le module avec plusieurs variantes d'options et leurs assertions), `vm` (x86_64-linux, KVM : test d'intégration en machine virtuelle du module, de polkit, de l'assistant privilégié, du démon et de son API ; voir « Tests » dans `docs/ARCHITECTURE.md`) et, si le `.xpi` signé est présent, `image-downloader-signed-version`.

### Ajouter un outil

```bash
cargo new crates/mon-outil
git add crates/mon-outil
nix build .#mon-outil     # paquet et app générés automatiquement
```

Réutilise `nixos-flakes-core` si besoin (`nixos-flakes-core = { path = "../nixos-flakes-core" }`). Pour un module NixOS dédié, ajoute `modules/mon-outil.nix`.

## Extension Firefox/Zen : Image Downloader Visible

Source (manifest V3) dans `pkgs/firefox-image-downloader-visible/src`. Le popup liste les images et vidéos *visibles à l'écran* de l'onglet actif (balises, fonds CSS, `<canvas>`, Shadow DOM) pour les prévisualiser, ouvrir, copier ou télécharger. Le script d'analyse n'est injecté qu'à l'ouverture du popup (`activeTab` + `scripting`), jamais en permanence. Permissions : `activeTab`, `scripting`, `downloads`.

**Tout télécharger** continue même si le popup est fermé (la file est portée par `background.js`) ; rouvert, le popup affiche la progression. Sur une page trop volumineuse pour être analysée en entier, un bandeau « Résultats partiels » invite à faire défiler jusqu'aux médias voulus puis à actualiser.

Popup : bouton **Actualiser** pour réanalyser la page, zone d'état (recherche, aucune image, erreur), analyse des iframes (repli sur le cadre principal si Firefox refuse un cadre), noms de fichiers propres et uniques au téléchargement (suffixe `-1`, `-2` en cas de collision), thème clair/sombre selon le système.

**Signature Mozilla.** Firefox release et Zen refusent toute extension non signée, même via les policies (`ExtensionSettings`). Deux modes :

| Mode | Paquet | Navigateur |
|------|--------|------------|
| Dev / ESR | `firefox-image-downloader-visible` (`.xpi` non signé, construit depuis les sources) | Firefox ESR, Nightly, Developer Edition |
| Production | `firefox-image-downloader-visible-signed` (`.xpi` signé commité) | Firefox release, Zen |

### Mode dev / ESR

```nix
{ pkgs, inputs, ... }:
{
  programs.firefox = {
    enable = true;
    package = pkgs.firefox-esr;
    policies = {
      Preferences."xpinstall.signatures.required" = {
        Value = false;
        Status = "locked";
      };
      ExtensionSettings = inputs.nixos-flakes.lib.mkImageDownloaderExtensionSettings {
        system = pkgs.stdenv.hostPlatform.system;
        useSigned = false;
      };
    };
  };
}
```

### Mode production

1. Récupérez une clé API (JWT issuer/secret) sur [addons.mozilla.org](https://addons.mozilla.org) (paramètres développeur).
2. À chaque changement de `version` dans `manifest.json`, signez (canal non listé) :

   ```bash
   nix run nixpkgs#web-ext -- sign --channel=unlisted \
     --api-key="$AMO_JWT_ISSUER" --api-secret="$AMO_JWT_SECRET" \
     --source-dir=pkgs/firefox-image-downloader-visible/src \
     --artifacts-dir=/tmp/web-ext-artifacts
   cp /tmp/web-ext-artifacts/*.xpi \
     pkgs/firefox-image-downloader-visible-signed/image-downloader-visible-signed.xpi
   ```

3. Committez le `.xpi`. Le paquet `-signed` n'existe que s'il est présent, et `nix flake check` vérifie que sa version correspond aux sources.

   **Attention** : ce contrôle ne compare que le numéro de version. Après toute modification des sources de l'extension, le `.xpi` signé est périmé : incrémente `version` dans `manifest.json` puis re-signe.

Firefox, via le module :

```nix
{ inputs, ... }:
{
  imports = [ inputs.nixos-flakes.nixosModules.image-downloader-visible ];

  programs.firefox.enable = true;
  programs.image-downloader-visible.enable = true; # useSigned = true par défaut
}
```

Sans `.xpi` signé, `useSigned = true` échoue avec une assertion explicite ; passez `useSigned = false` pour le mode dev/ESR.

Zen Browser (via l'override `extraPolicies` de `youwen5/zen-browser-flake`) :

```nix
{ inputs, pkgs, ... }:
{
  environment.systemPackages = [
    (inputs.zen-browser.packages.${pkgs.stdenv.hostPlatform.system}.default.override {
      extraPolicies.ExtensionSettings = inputs.nixos-flakes.lib.mkImageDownloaderExtensionSettings {
        system = pkgs.stdenv.hostPlatform.system;
        useSigned = true;
      };
    })
  ];
}
```

### Test rapide sans signer

```bash
nix run nixpkgs#web-ext -- run --source-dir=pkgs/firefox-image-downloader-visible/src
```

Ou `about:debugging#/runtime/this-firefox` → « Charger un module complémentaire temporaire… » → `manifest.json` (disparaît au redémarrage).

## Licence

GPL-3.0-or-later — voir [LICENSE](LICENSE).
