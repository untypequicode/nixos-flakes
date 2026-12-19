{
  description = "Recueil d'outils Nix/NixOS de untypequicode";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];

      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;

      nixpkgsFor = forAllSystems (system: import nixpkgs { inherit system; });

      # { packages, checks, tools } par système
      buildFor = forAllSystems (system: import ./nix { pkgs = nixpkgsFor.${system}; });

      extensionsFor = forAllSystems (
        system:
        import ./nix/extensions.nix {
          pkgs = nixpkgsFor.${system};
          root = ./.;
        }
      );
    in
    {
      packages = forAllSystems (system: buildFor.${system}.packages // extensionsFor.${system}.packages);

      apps = forAllSystems (
        system:
        let
          tools = builtins.mapAttrs (_: pkg: {
            type = "app";
            program = nixpkgs.lib.getExe pkg;
            meta = pkg.meta or { };
          }) buildFor.${system}.tools;
        in
        tools // { default = tools.nixos-flakes; }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = nixpkgsFor.${system};
          nixFiles = nixpkgs.lib.fileset.toSource {
            root = ./.;
            fileset = nixpkgs.lib.fileset.fileFilter (f: f.hasExt "nix") ./.;
          };
        in
        buildFor.${system}.checks
        // extensionsFor.${system}.checks
        # Test d'intégration en machine virtuelle (KVM) : voir nix/vm-test.nix.
        // nixpkgs.lib.optionalAttrs (system == "x86_64-linux") {
          vm = import ./nix/vm-test.nix { inherit pkgs self; };
        }
        // {
          # Formatage de tous les .nix (même formateur que `nix fmt`).
          nixfmt =
            pkgs.runCommand "nixos-flakes-nixfmt"
              {
                nativeBuildInputs = [
                  pkgs.nixfmt
                  pkgs.findutils
                ];
              }
              ''
                find ${nixFiles} -name '*.nix' -print0 | xargs -0 nixfmt --check
                touch $out
              '';

          # Évaluation (sans construction) d'un système NixOS minimal important les modules.
          nixos-module-eval =
            let
              inherit (nixpkgs) lib;
              mkEvalMod =
                extra:
                nixpkgs.lib.nixosSystem {
                  inherit system;
                  modules = [
                    self.nixosModules.default
                    self.nixosModules.image-downloader-visible
                    {
                      system.stateVersion = "25.11";
                      boot.loader.grub.enable = false;
                      fileSystems."/" = {
                        device = "/dev/null";
                        fsType = "ext4";
                      };
                      users.users.alice.isNormalUser = true;
                      programs.firefox.enable = true;
                      programs.image-downloader-visible.enable = true;
                    }
                    extra
                  ];
                };
              mkEval =
                nixosFlakes:
                mkEvalMod {
                  services.nixos-flakes = {
                    enable = true;
                    interval = "daily";
                    user = "alice";
                  }
                  // nixosFlakes;
                };

              # Défaut : /etc/nixos, dépôt à root avec ACL pour alice.
              defaults = mkEval { systemRepo.owner = "alice"; };
              # Dépôt personnel (chemin avec espace) et configuration nommée : pas d'ACL.
              home = mkEval {
                flakePath = "/home/alice/ma config";
                flakeAttr = "laptop";
                dashboard.port = 7400;
                systemRepo.owner = "alice";
              };
              # Dépôt hors /etc et hors du dossier personnel : ACL sur ce chemin.
              srv = mkEval {
                flakePath = "/srv/nixos";
                systemRepo.owner = "alice";
              };
              # Sans tableau de bord : le démon sert seulement l'API.
              # Application au prochain démarrage : règle polkit sur `apply boot` seulement.
              boot = mkEval { applyMode = "boot"; };
              nodash = mkEval { dashboard.package = null; };
              # Ancienne option de la GUI : ignorée avec un avertissement, jamais bloquante.
              oldgui = mkEval { gui.enable = true; };
              # `interval` sans `user` : assertion en échec (la toplevel n'est pas évaluée).
              nouser = mkEval { user = null; };
              # Ancienne option renommée : toujours acceptée.
              legacy = mkEvalMod {
                services.nixos-flakes.enable = true;
                services.nixos-flakes.user = "alice";
                services.nixos-flakes.autoUpgrade.interval = "weekly";
              };

              # Comparaisons de texte : sans contexte de store (interdit dans une regex).
              noCtx = builtins.unsafeDiscardStringContext;
              etc = e: noCtx e.config.environment.etc."nixos-flakes/config.toml".text;
              helperOf = e: noCtx "${e.config.services.nixos-flakes.package}/libexec/nixos-flakes-helper";
              timer = e: e.config.systemd.user.timers.nixos-flakes-upgrade;
              userUnit = e: e.config.systemd.user.services.nixos-flakes-upgrade;
              daemonUnit = e: e.config.systemd.user.services.nixos-flakes-daemon;
              polkitRule = e: noCtx e.config.security.polkit.extraConfig;
              rules = e: e.config.systemd.tmpfiles.rules;
              has = lib.any (lib.hasInfix "A+ /srv/nixos");
              failedAssertions = e: map (a: a.message) (lib.filter (a: !a.assertion) e.config.assertions);
              checked =
                assert lib.assertMsg (lib.hasInfix ''system_repo = "/etc/nixos"'' (
                  etc defaults
                )) "défaut /etc/nixos";
                assert lib.assertMsg (!lib.hasInfix "system_attr" (etc defaults)) "pas d'attribut par défaut";
                assert lib.assertMsg (lib.hasInfix ''helper = "${helperOf defaults}"'' (
                  etc defaults
                )) "config.toml donne l'assistant privilégié";
                assert lib.assertMsg (lib.hasInfix ''system_repo = "/home/alice/ma config"'' (
                  etc home
                )) "flakePath personnalisé";
                assert lib.assertMsg (lib.hasInfix ''system_attr = "laptop"'' (etc home)) "flakeAttr écrit";
                # Tableau de bord : port écrit dans les défauts système, xdg-open dans le PATH du démon.
                assert lib.assertMsg (lib.hasInfix "dashboard_port = 7319" (etc defaults)) "port par défaut";
                assert lib.assertMsg (lib.hasInfix "dashboard_port = 7400" (etc home)) "dashboard.port écrit";
                assert lib.assertMsg (lib.any (
                  p: lib.hasPrefix "xdg-utils" (p.pname or p.name or "")
                ) (daemonUnit defaults).path) "xdg-utils dans le PATH du démon";
                # SPA servie par défaut (paquet du flake) ; `dashboard.package = null` la retire.
                assert lib.assertMsg (
                  noCtx (daemonUnit defaults).environment.NIXOS_FLAKES_DASHBOARD_DIR
                  == noCtx "${self.packages.${system}.nixos-flakes-dashboard}"
                ) "SPA du flake servie par défaut";
                assert lib.assertMsg (
                  !((daemonUnit nodash).environment ? NIXOS_FLAKES_DASHBOARD_DIR)
                ) "dashboard.package = null : pas de SPA";
                # Mise à niveau automatique : minuteur utilisateur, plus aucun service root.
                assert lib.assertMsg (
                  (timer defaults).timerConfig.OnCalendar == "daily"
                ) "OnCalendar du minuteur utilisateur";
                assert lib.assertMsg ((timer defaults).timerConfig.Persistent) "minuteur Persistent";
                assert lib.assertMsg (lib.elem "timers.target" (timer defaults).wantedBy) "minuteur activé";
                assert lib.assertMsg (lib.hasSuffix " upgrade --notify" (userUnit defaults)
                .serviceConfig.ExecStart) "service utilisateur : upgrade --notify";
                assert lib.assertMsg (
                  (userUnit defaults).unitConfig.ConditionUser == "alice"
                ) "service réservé à user";
                assert lib.assertMsg (!(userUnit defaults).restartIfChanged) "pas de redémarrage en plein switch";
                assert lib.assertMsg (
                  !(defaults.config.systemd.services ? nixos-flakes-upgrade)
                  && !(defaults.config.systemd.timers ? nixos-flakes-upgrade)
                ) "plus de service root de mise à niveau";
                # Règle polkit : `apply <mode>` de l'assistant, pour alice seulement.
                assert lib.assertMsg defaults.config.security.polkit.enable "polkit activé";
                # NixOS 26.11 : l'enveloppe setuid de pkexec n'est plus installée par défaut.
                assert lib.assertMsg defaults.config.security.wrappers.pkexec.enable "enveloppe setuid de pkexec";
                assert lib.assertMsg (lib.hasInfix ''"${helperOf defaults} apply switch"'' (
                  polkitRule defaults
                )) "règle : command_line exacte";
                assert lib.assertMsg (lib.hasInfix ''apply_mode = "switch"'' (
                  etc defaults
                )) "apply_mode par défaut";
                assert lib.assertMsg (lib.hasInfix ''apply_mode = "boot"'' (etc boot)) "apply_mode boot écrit";
                assert lib.assertMsg (
                  lib.hasInfix ''"${helperOf boot} apply boot"'' (polkitRule boot)
                  && !lib.hasInfix "apply switch" (polkitRule boot)
                ) "règle boot : command_line exacte, sans apply switch";
                assert lib.assertMsg (lib.hasInfix ''action.lookup("program") == "${helperOf defaults}"'' (
                  polkitRule defaults
                )) "règle : programme exact";
                assert lib.assertMsg (lib.hasInfix ''subject.user == "alice"'' (
                  polkitRule defaults
                )) "règle : utilisateur";
                assert lib.assertMsg (lib.hasInfix "io.github.untypequicode.nixos-flakes.helper" (
                  polkitRule defaults
                )) "règle : action";
                assert lib.assertMsg
                  (lib.elem defaults.config.services.nixos-flakes.package defaults.config.environment.systemPackages)
                  "paquet (et sa politique polkit) dans le profil système";
                # ACL avec masque, hors dossier personnel seulement.
                assert lib.assertMsg (
                  !lib.any (lib.hasInfix "A+ /home/alice") (rules home)
                ) "pas d'ACL dans le dossier personnel";
                assert lib.assertMsg (lib.any (lib.hasInfix "A+ /etc/nixos") (rules defaults)) "ACL sur /etc/nixos";
                assert lib.assertMsg (lib.any (r: lib.hasInfix "A+ /etc/nixos" r && lib.hasInfix "m::rwX" r) (
                  rules defaults
                )) "ACL avec masque m::rwX";
                assert lib.assertMsg (has (rules srv)) "ACL sur /srv/nixos";
                # `interval` sans `user` refusé ; alias historique conservé.
                assert lib.assertMsg (lib.any (lib.hasInfix "services.nixos-flakes.user") (
                  failedAssertions nouser
                )) "interval sans user refusé";
                assert lib.assertMsg (failedAssertions defaults == [ ]) "aucune assertion en échec par défaut";
                assert lib.assertMsg (
                  (timer legacy).timerConfig.OnCalendar == "weekly"
                ) "alias autoUpgrade.interval";
                assert lib.assertMsg (
                  lib.any (lib.hasInfix "gui.enable") oldgui.config.warnings && failedAssertions oldgui == [ ]
                ) "gui.enable : avertissement non bloquant";
                [
                  defaults
                  home
                  srv
                  legacy
                  oldgui
                ];
            in
            pkgs.runCommand "nixos-flakes-module-eval" { } ''
              ${lib.concatMapStringsSep "\n" (
                e: "echo ${builtins.unsafeDiscardStringContext e.config.system.build.toplevel.drvPath} >> $out"
              ) checked}
            '';
        }
      );

      formatter = forAllSystems (system: nixpkgsFor.${system}.nixfmt);

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgsFor.${system};
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              cargo
              rustc
              clippy
              rustfmt
              rust-analyzer
              pkg-config
              git
              nix
              libnotify
              nixfmt
              # Tableau de bord (dashboard/) : pnpm dev, pnpm generate, pnpm test.
              nodejs_22
              pnpm_10
            ];
            RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
          };
        }
      );

      # Fonction partagée : construit l'entrée `ExtensionSettings` (schéma des
      # policies entreprise Firefox/Gecko) pour l'extension Image Downloader
      # Visible. Réutilisable telle quelle pour :
      #   - programs.firefox.policies.ExtensionSettings (voir nixosModules.image-downloader-visible)
      #   - l'override extraPolicies de youwen5/zen-browser-flake (voir README.md)
      lib = {
        mkImageDownloaderExtensionSettings =
          {
            system,
            useSigned ? true,
          }:
          let
            xpi =
              if useSigned then
                self.packages.${system}.firefox-image-downloader-visible-signed
              else
                self.packages.${system}.firefox-image-downloader-visible;
          in
          {
            "image-downloader-visible@untypequicode.dev" = {
              installation_mode = "force_installed";
              install_url = "file://${xpi}/image-downloader-visible.xpi";
            };
          };
      };

      overlays.default =
        final: _prev:
        (import ./nix {
          pkgs = final;
          root = ./.;
        }).tools
        // (import ./nix/extensions.nix {
          pkgs = final;
          root = ./.;
        }).packages;

      nixosModules = {
        default = self.nixosModules.nixos-flakes;
        nixos-flakes = import ./modules/nixos-flakes.nix self;
        image-downloader-visible = import ./modules/browser-extensions.nix self;
      };
    };
}
