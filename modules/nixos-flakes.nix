# Module NixOS de nixos-flakes. `self` est le flake (voir flake.nix).
self:
{
  config,
  options,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.services.nixos-flakes;
  system = pkgs.stdenv.hostPlatform.system;
  inherit (lib) mkOption mkEnableOption types;

  # Chemin absolu en `str` (et non `path`) : un chemin d'exécution ne doit pas être copié dans le store.
  absPath = types.strMatching "/.*";

  hasUser = name: config.users.users ? ${name};

  # Le dépôt système est dans le dossier personnel de son propriétaire déclaré : il lui appartient
  # déjà, inutile d'y poser une ACL.
  ownerHome =
    if cfg.systemRepo.owner != null && hasUser cfg.systemRepo.owner then
      config.users.users.${cfg.systemRepo.owner}.home
    else
      null;
  repoOwnedByOwner =
    ownerHome != null
    && ownerHome != ""
    && lib.hasPrefix "${lib.removeSuffix "/" ownerHome}/" cfg.systemRepo.path;

  # Assistant privilégié du paquet (non enveloppé) et son action polkit.
  helperPath = "${cfg.package}/libexec/nixos-flakes-helper";
  polkitAction = "io.github.untypequicode.nixos-flakes.helper";

  # Défauts système lus par la CLI, le démon et l'assistant privilégié (mêmes clés que le config.toml
  # utilisateur, plus `helper`).
  systemDefaults = ''
    system_repo = ${builtins.toJSON cfg.flakePath}
    helper = ${builtins.toJSON helperPath}
    dashboard_port = ${toString cfg.dashboard.port}
    apply_mode = ${builtins.toJSON cfg.applyMode}
  ''
  + lib.optionalString (cfg.flakeAttr != null) ''
    system_attr = ${builtins.toJSON cfg.flakeAttr}
  '';

  # Anciens `enable` (booléens) : la mise à niveau automatique s'active désormais
  # en donnant une valeur à `services.nixos-flakes.interval`.
  legacyEnablePaths = [
    [
      "services"
      "nixos-auto-upgrade-custom"
      "enable"
    ]
    [
      "services"
      "nixos-flakes"
      "autoUpgrade"
      "enable"
    ]
  ];
  legacyEnableSet = lib.filter (p: lib.getAttrFromPath p config != null) legacyEnablePaths;
  legacyEnabled = lib.any (p: lib.getAttrFromPath p config == true) legacyEnablePaths;

  renamed =
    from: to:
    lib.mkRenamedOptionModule from [
      "services"
      "nixos-flakes"
      to
    ];
in
{
  imports = [
    (renamed [ "services" "nixos-auto-upgrade-custom" "interval" ] "interval")
    (renamed [ "services" "nixos-flakes" "autoUpgrade" "interval" ] "interval")
    (renamed [ "services" "nixos-flakes" "autoUpgrade" "flakePath" ] "flakePath")
    (renamed [ "services" "nixos-flakes" "autoUpgrade" "user" ] "user")

    # Le tableau de bord est inclus dans le démon : ces options sont ignorées. Elles restent
    # acceptées (avertissement, pas d'erreur) pour qu'une mise à jour du flake ne casse pas
    # l'évaluation des configurations qui les définissent encore.
    (
      let
        removed = [
          [
            "services"
            "nixos-flakes"
            "gui"
            "enable"
          ]
          [
            "services"
            "nixos-flakes"
            "guiPackage"
          ]
        ];
        isSet = p: lib.getAttrFromPath p config != null;
      in
      {
        options = lib.foldl' lib.recursiveUpdate { } (
          map (
            p:
            lib.setAttrByPath p (mkOption {
              type = types.nullOr types.anything;
              default = null;
              visible = false;
              description = "Obsolète et ignorée : le tableau de bord est inclus dans le démon.";
            })
          ) removed
        );
        config.warnings = map (
          p:
          "⚠⚠⚠ nixos-flakes : l'option `${lib.showOption p}` est OBSOLÈTE et IGNORÉE. "
          + "L'interface graphique (iced) a été remplacée par le tableau de bord web, inclus dans "
          + "le démon (`services.nixos-flakes.enable`) et ouvert par l'icône d'état ou "
          + "`nixos-flakes open`. Supprimez cette option de votre configuration : elle pourra "
          + "devenir une erreur dans une version future."
        ) (lib.filter isSet removed);
      }
    )

    # Anciens `enable` : acceptés avec un avertissement. `true` sans `interval` garde l'ancien
    # comportement (mise à niveau quotidienne).
    {
      options = lib.foldl' lib.recursiveUpdate { } (
        map (
          p:
          lib.setAttrByPath p (mkOption {
            type = types.nullOr types.bool;
            default = null;
            visible = false;
            description = "Obsolète : voir `services.nixos-flakes.interval`.";
          })
        ) legacyEnablePaths
      );
      config = {
        warnings = map (
          p:
          "L'option `${lib.showOption p}` est obsolète : la mise à niveau automatique s'active en "
          + "définissant `services.nixos-flakes.interval` (par exemple \"daily\"). Par compatibilité, "
          + "`true` sans `interval` équivaut à `interval = \"daily\"`."
        ) legacyEnableSet;
        services.nixos-flakes.interval = lib.mkIf legacyEnabled (lib.mkDefault "daily");
      };
    }
  ];

  options.services.nixos-flakes = {
    enable = mkEnableOption ''
      le démon nixos-flakes : processus de fond de la session qui héberge l'icône d'état dans la
      zone de notification et surveille les mises à jour. Le service utilisateur est lié à
      `graphical-session.target` : celui-ci n'est atteint que si la session le démarre
      (`niri-session`, ou tout lanceur de session qui active `graphical-session.target` et importe
      `WAYLAND_DISPLAY` dans l'environnement systemd utilisateur)'';

    package = mkOption {
      type = types.package;
      default = self.packages.${system}.nixos-flakes;
      defaultText = lib.literalExpression "nixos-flakes.packages.\${system}.nixos-flakes";
      description = "Paquet de la CLI `nixos-flakes` (qui contient le démon).";
    };

    interval = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "04:00";
      description = ''
        Fréquence (format `systemd.time`) de la mise à niveau automatique du dépôt système :
        minuteur **utilisateur** (`Persistent`, sans linger) qui lance `nixos-flakes upgrade --notify`
        dans la session de `user` (obligatoire) ; la mise à jour tourne en utilisateur et seule
        l'application passe par l'assistant privilégié, autorisé sans mot de passe pour `user` par
        une règle polkit. Elle ne s'exécute que lorsqu'une session est ouverte et se rattrape à
        l'ouverture suivante. `null` : pas de mise à niveau automatique.
      '';
    };

    flakePath = mkOption {
      type = absPath;
      default = "/etc/nixos";
      example = "/home/alice/nixos-config";
      description = ''
        Chemin absolu du dépôt système (dépôt flake de la configuration NixOS). Il peut se
        trouver n'importe où, par exemple dans le dossier personnel de `user` ou sous `/srv`.
        Il est écrit dans `/etc/nixos-flakes/config.toml`, lu par la CLI et le démon
        comme défaut système (une valeur choisie par l'utilisateur dans sa configuration prime pour
        la mise à jour) ; l'assistant privilégié applique toujours ce chemin. Son propriétaire doit
        pouvoir y créer des fichiers (voir `systemRepo.owner`).
        Si le flake est dans un sous-dossier d'un dépôt git qui appartient à un autre
        utilisateur que root, ajoutez aussi la racine du dépôt à `programs.git.config.safe.directory`.
      '';
    };

    flakeAttr = mkOption {
      type = types.nullOr (types.strMatching "[A-Za-z0-9_][A-Za-z0-9._-]*");
      default = null;
      example = "laptop";
      description = ''
        Nom de la configuration `nixosConfigurations.<nom>` à appliquer. `null` : le nom
        d'hôte de la machine (comportement de `nixos-rebuild`). Écrit dans
        `/etc/nixos-flakes/config.toml`, où l'assistant privilégié le lit.
      '';
    };

    applyMode = mkOption {
      type = types.enum [
        "switch"
        "boot"
      ];
      default = "switch";
      example = "boot";
      description = ''
        Mode d'application de la mise à niveau automatique. `"switch"` : la nouvelle génération est
        activée tout de suite, pendant la session. `"boot"` : elle est seulement installée comme
        génération par défaut et activée au prochain démarrage ; rien ne change pendant la session
        (le noyau et les services en cours ne bougent pas). Écrit dans
        `/etc/nixos-flakes/config.toml` (`apply_mode`), lu par la CLI et le démon ; la règle polkit
        n'autorise sans mot de passe que `apply <mode>` pour ce mode exactement.
      '';
    };

    user = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "alice";
      description = ''
        Utilisateur de la machine. Le démon (service utilisateur) n'est lancé que pour lui.
        La mise à niveau automatique (minuteur utilisateur) s'exécute dans sa session et la règle
        polkit l'autorise, lui seul, à lancer `apply <applyMode>` de l'assistant privilégié sans mot de
        passe. Obligatoire quand `interval` est défini.
        `null` : le démon peut être lancé pour tout utilisateur.
      '';
    };

    systemRepo = {
      owner = mkOption {
        type = types.nullOr types.str;
        default = null;
        example = "alice";
        description = ''
          Utilisateur autorisé à écrire dans le dépôt système (`systemRepo.path`) sans
          être root, par exemple pour que le tableau de bord lance `nix flake update` et valide
          `flake.lock`. Quand le dépôt appartient à root (par exemple `/etc/nixos`), on accorde une
          ACL (lecture/écriture, héritée par les nouveaux fichiers) via systemd-tmpfiles,
          et git accepte ce dépôt (`safe.directory`, chemin exact, jamais `*`).
          Nécessite un système de fichiers avec ACL (ext4, btrfs, xfs…).
          Quand `systemRepo.path` est dans le dossier personnel de cet utilisateur, il en est
          déjà propriétaire : aucune ACL n'est posée.
          `null` : aucune modification des droits.
        '';
      };

      path = mkOption {
        type = absPath;
        default = cfg.flakePath;
        defaultText = lib.literalExpression "config.services.nixos-flakes.flakePath";
        example = "/home/alice/nixos-config";
        description = "Chemin absolu du dépôt système concerné par `systemRepo.owner`.";
      };
    };

    dashboard = {
      port = mkOption {
        type = types.port;
        default = 7319;
        example = 7400;
        description = ''
          Port du tableau de bord, servi par le démon sur `127.0.0.1` seulement (jamais sur le
          réseau). Écrit dans `/etc/nixos-flakes/config.toml` (`dashboard_port`) ; une valeur
          `dashboard_port` de la configuration utilisateur prime. Changer de port demande de
          redémarrer le démon.
        '';
      };

      package = mkOption {
        type = types.nullOr types.package;
        default = self.packages.${system}.nixos-flakes-dashboard;
        defaultText = lib.literalExpression "nixos-flakes.packages.\${system}.nixos-flakes-dashboard";
        description = ''
          Interface web construite (SPA statique) servie par le démon, exportée dans
          `NIXOS_FLAKES_DASHBOARD_DIR`. `null` : le démon sert une page indiquant que le
          tableau de bord n'est pas installé (l'API reste disponible pour la CLI).
        '';
      };
    };

    githubTokenFile = mkOption {
      type = types.nullOr absPath;
      default = null;
      example = "/run/secrets/github-token";
      description = ''
        Chemin d'un fichier contenant le jeton GitHub (jeton brut, `github.com=JETON` ou
        `access-tokens = github.com=JETON`), par exemple géré par sops-nix ou agenix.
        Exporté dans `NIXOS_FLAKES_GITHUB_TOKEN_FILE` (session, démon de session
        et mise à niveau automatique) : l'interface, la CLI, le démon
        et la mise à niveau l'utilisent en lecture seule.
        Le type est `str` et non `path` pour qu'un chemin d'exécution ne soit pas copié dans
        le store : le contenu du fichier n'est jamais écrit dans la configuration Nix.
        Le fichier doit être lisible par chaque utilisateur concerné (la mise à niveau
        automatique tourne en `user`).
        `null` : jeton géré depuis l'interface (`~/.config/nixos-flakes/github-token`).
        Remarque : `/etc/nix/access-tokens.conf` (ligne `extra-access-tokens = github.com=JETON`),
        souvent en root 600, n'est pas lisible par `nix` lancé en utilisateur : son jeton est alors
        ignoré (limite de 60 requêtes/h). nixos-flakes le détecte et l'utilise s'il est lisible ;
        pour le rendre lisible, par exemple
        `install -m 640 -g users /chemin/source /etc/nix/access-tokens.conf`, ou enregistrez
        un jeton dans l'interface, ou pointez cette option vers un fichier lisible.
      '';
    };

  };

  config = lib.mkMerge [
    (lib.mkIf (cfg.enable || cfg.interval != null) {
      # Dépôt système par défaut de la machine : l'emplacement n'est pas figé à /etc/nixos.
      # Fichier root (lien vers le store) : seule source de l'assistant privilégié.
      environment.etc."nixos-flakes/config.toml".text = systemDefaults;
      # Le paquet dans le profil système lie sa politique polkit
      # (/run/current-system/sw/share/polkit-1/actions) ; pkexec vient de polkit.
      environment.systemPackages = [ cfg.package ];
      security.polkit = {
        enable = true;
      }
      # Depuis NixOS 26.11, l'enveloppe setuid de pkexec n'est plus installée par défaut : sans
      # elle, pkexec ne peut pas élever les droits et l'assistant privilégié est injoignable
      # (`/run/wrappers/bin/pkexec` absent). Option absente des nixpkgs plus anciens, où
      # l'enveloppe est toujours là.
      // lib.optionalAttrs (options.security.polkit ? enablePkexecWrapper) {
        enablePkexecWrapper = true;
      };
    })

    (lib.mkIf cfg.enable {
      environment.systemPackages = [ cfg.package ];

      systemd.user.services.nixos-flakes-daemon = {
        description = "Démon nixos-flakes (icône d'état et vérification des mises à jour)";
        # Pas de redémarrage pendant l'activation : le démon exécute souvent lui-même ce
        # changement (job « Appliquer ») et le couperait. Il se relance seul une fois le job
        # terminé s'il détecte une nouvelle version.
        restartIfChanged = false;
        wantedBy = [ "graphical-session.target" ];
        partOf = [ "graphical-session.target" ];
        after = [ "graphical-session.target" ];
        unitConfig = {
          # Au plus 5 démarrages en 60 s : évite une boucle de redémarrage serrée.
          StartLimitIntervalSec = 60;
          StartLimitBurst = 5;
        }
        // lib.optionalAttrs (cfg.user != null) {
          # Réservé à l'utilisateur configuré ; les autres sessions ne le lancent pas.
          ConditionUser = cfg.user;
        };
        # Binaires externes (git, nix, notify-send, xdg-open, systemctl) résolus via PATH.
        path = [
          pkgs.git
          config.nix.package
          pkgs.libnotify
          pkgs.xdg-utils
          config.systemd.package
        ];
        environment =
          lib.optionalAttrs (cfg.githubTokenFile != null) {
            NIXOS_FLAKES_GITHUB_TOKEN_FILE = cfg.githubTokenFile;
          }
          // lib.optionalAttrs (cfg.dashboard.package != null) {
            NIXOS_FLAKES_DASHBOARD_DIR = "${cfg.dashboard.package}";
          };
        serviceConfig = {
          ExecStart = "${lib.getExe cfg.package} daemon";
          Restart = "on-failure";
          # Si WAYLAND_DISPLAY ou le bus ne sont pas encore prêts, on retente un peu plus tard.
          RestartSec = 2;
          TimeoutStopSec = 10;
          # Ni NoNewPrivileges ni filtre seccomp : le démon lance pkexec.
        };
      };
    })

    (lib.mkIf (cfg.interval != null) {
      # Mise à niveau automatique : minuteur UTILISATEUR (la mise à jour tourne avec l'agent SSH et
      # le jeton de l'utilisateur) ; seule l'application passe par l'assistant privilégié, autorisé
      # sans mot de passe par la règle polkit ci-dessous. Sans linger : elle ne s'exécute que
      # dans une session ouverte et se rattrape à l'ouverture suivante (`Persistent`).
      systemd.user.services.nixos-flakes-upgrade = {
        description = "Mise à niveau automatique du système NixOS via flakes";
        # Ne jamais redémarrer le service en plein `switch`.
        restartIfChanged = false;
        unitConfig = lib.optionalAttrs (cfg.user != null) {
          ConditionUser = cfg.user;
        };
        # Binaires externes (git, nix, notify-send) résolus via PATH ; pkexec via /run/wrappers/bin.
        path = [
          pkgs.git
          config.nix.package
          pkgs.libnotify
        ];
        environment = lib.optionalAttrs (cfg.githubTokenFile != null) {
          NIXOS_FLAKES_GITHUB_TOKEN_FILE = cfg.githubTokenFile;
        };
        serviceConfig = {
          Type = "oneshot";
          # Reconstruction longue possible, mais pas indéfinie.
          TimeoutStartSec = "6h";
          Nice = 10;
          IOSchedulingClass = "idle";
          ExecStart = "${lib.getExe cfg.package} upgrade --notify";
        };
      };

      systemd.user.timers.nixos-flakes-upgrade = {
        description = "Minuteur de la mise à niveau automatique NixOS";
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnCalendar = cfg.interval;
          Persistent = true;
        };
      };

      # `apply <applyMode>` de l'assistant privilégié, sans mot de passe, pour `user` seulement. pkexec
      # fournit `program` (chemin réel) et `command_line` (argv joint par des espaces, chemin tel
      # que passé à pkexec) ; l'assistant refuse tout autre découpage des arguments. Tout le reste
      # retombe sur `auth_admin_keep` (politique du paquet).
      security.polkit.extraConfig = lib.mkIf (cfg.user != null) ''
        // nixos-flakes : mise à niveau automatique sans mot de passe.
        polkit.addRule(function(action, subject) {
          if (action.id == ${builtins.toJSON polkitAction} &&
              subject.user == ${builtins.toJSON cfg.user} &&
              action.lookup("program") == ${builtins.toJSON helperPath} &&
              action.lookup("command_line") == ${builtins.toJSON "${helperPath} apply ${cfg.applyMode}"}) {
            return polkit.Result.YES;
          }
        });
      '';
    })

    (lib.mkIf (cfg.systemRepo.owner != null && !repoOwnedByOwner) {
      # Chemin absent (pas encore créé) : systemd-tmpfiles ignore silencieusement la ligne.
      systemd.tmpfiles.rules = [
        # `A+` : ACL récursive (X = exécution sur les dossiers seulement) ; `d:` = ACL par défaut
        # héritée par les nouveaux fichiers ; `m::rwX` : sans masque suffisant (par exemple `r-x`
        # hérité de /etc), l'ACL nommée serait inopérante et le propriétaire ne pourrait pas créer
        # de fichier à la racine du dépôt (écriture de flake.lock par renommage).
        "A+ ${cfg.systemRepo.path} - - - - u:${cfg.systemRepo.owner}:rwX,m::rwX,d:u:${cfg.systemRepo.owner}:rwX,d:m::rwX"
      ];
    })

    # root (assistant privilégié) et les outils lisent un dépôt qui n'est pas à eux : git et
    # nix (libgit2, qui lit /etc/gitconfig) doivent l'accepter malgré le propriétaire différent.
    (lib.mkIf (cfg.systemRepo.owner != null || cfg.user != null) {
      programs.git = {
        enable = true;
        config.safe.directory = lib.unique (
          [ cfg.flakePath ] ++ lib.optional (cfg.systemRepo.owner != null) cfg.systemRepo.path
        );
      };
    })

    (lib.mkIf (cfg.githubTokenFile != null) {
      environment.sessionVariables.NIXOS_FLAKES_GITHUB_TOKEN_FILE = cfg.githubTokenFile;
    })

    {
      assertions = [
        {
          assertion = cfg.interval == null || cfg.user != null;
          message = "services.nixos-flakes.interval est défini mais services.nixos-flakes.user ne l'est pas : la mise à niveau automatique est un minuteur utilisateur, indiquez l'utilisateur qui l'exécute (par exemple services.nixos-flakes.user = \"alice\";).";
        }
        {
          assertion = cfg.user == null || hasUser cfg.user;
          message = "services.nixos-flakes.user = \"${toString cfg.user}\" n'existe pas dans users.users.";
        }
        {
          assertion = cfg.systemRepo.owner == null || hasUser cfg.systemRepo.owner;
          message = "services.nixos-flakes.systemRepo.owner = \"${toString cfg.systemRepo.owner}\" n'existe pas dans users.users.";
        }
        {
          assertion =
            cfg.systemRepo.owner == null
            || repoOwnedByOwner
            || builtins.match "[^[:space:],:]+" cfg.systemRepo.path != null;
          message = "services.nixos-flakes.systemRepo.path ne doit contenir ni espace, ni `:`, ni `,` quand une ACL est posée (règle systemd-tmpfiles/ACL ; hors du dossier personnel de systemRepo.owner).";
        }
      ];
    }
  ];
}
