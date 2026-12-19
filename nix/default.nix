# Packaging des outils Rust : { packages, checks } pour un `pkgs` donné.
{
  pkgs,
  root ? ../.,
}:
let
  inherit (pkgs) lib;
  discovery = import ./crates.nix { inherit lib root; };

  src = lib.fileset.toSource {
    inherit root;
    fileset = lib.fileset.unions [
      (root + "/Cargo.toml")
      (root + "/Cargo.lock")
      (root + "/crates")
    ];
  };

  cargoLock.lockFile = root + "/Cargo.lock";

  cargoToml = builtins.fromTOML (builtins.readFile (root + "/Cargo.toml"));
  version = cargoToml.workspace.package.version;

  # Binaires externes appelés par `nixos-flakes-core` via PATH.
  # (suffixe : ne masque pas les wrappers setuid / le système.)
  runtimePath = lib.makeBinPath [
    pkgs.git
    pkgs.nix
    pkgs.libnotify
    # `nixos-flakes open` et le démon ouvrent le navigateur avec xdg-open.
    pkgs.xdg-utils
  ];
  systemPath = "/run/wrappers/bin:/run/current-system/sw/bin";

  # Tableau de bord (SPA statique), servi par le démon ; voir nix/dashboard.nix.
  dashboard = import ./dashboard.nix { inherit pkgs root version; };

  # Réglages propres à certains outils, indexés par nom de crate.
  extras = {
    nixos-flakes = {
      nativeBuildInputs = [
        pkgs.installShellFiles
        pkgs.copyDesktopItems
      ];
      # Entrée de bureau : ouvre le tableau de bord (démarre le démon si besoin), sans dépendre
      # de la zone de notification (GNOME n'en a pas sans AppIndicator).
      desktopItems = [
        (pkgs.makeDesktopItem {
          name = "nixos-flakes";
          desktopName = "Gestion des flakes";
          genericName = "Gestionnaire de flakes NixOS";
          comment = "Mettre à jour et appliquer les flakes de la machine";
          exec = "nixos-flakes open";
          terminal = false;
          categories = [
            "System"
            "Settings"
          ];
          icon = "nixos-flakes";
        })
      ];
      # L'assistant privilégié va dans libexec, hors de bin et sans enveloppe : pkexec le lance
      # avec un environnement propre et la politique polkit désigne son chemin exact.
      postInstall = ''
        install -Dm644 crates/nixos-flakes/assets/nixos-flakes.svg \
          $out/share/icons/hicolor/scalable/apps/nixos-flakes.svg
        mkdir -p $out/libexec
        mv $out/bin/nixos-flakes-helper $out/libexec/nixos-flakes-helper
        install -d $out/share/polkit-1/actions
        substitute ${./nixos-flakes.policy.in} \
          $out/share/polkit-1/actions/io.github.untypequicode.nixos-flakes.policy \
          --subst-var-by helper $out/libexec/nixos-flakes-helper
      ''
      # Complétions générées par le binaire lui-même (impossible en compilation croisée).
      + lib.optionalString (pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform) ''
        installShellCompletion --cmd nixos-flakes \
          --bash <($out/bin/nixos-flakes completions bash) \
          --zsh <($out/bin/nixos-flakes completions zsh) \
          --fish <($out/bin/nixos-flakes completions fish)
      '';
      # Repli quand /etc/nixos-flakes/config.toml ne donne pas `helper` : l'assistant du même paquet.
      # Idem pour le tableau de bord : `nix run .#nixos-flakes -- daemon` sert la SPA du même
      # flake (le module NixOS pose sa propre valeur, `dashboard.package`).
      wrapArgs = "--set-default NIXOS_FLAKES_HELPER $out/libexec/nixos-flakes-helper --set-default NIXOS_FLAKES_DASHBOARD_DIR ${dashboard}";
    };
  };

  mkTool =
    crate:
    let
      extra = extras.${crate.name} or { };
    in
    pkgs.rustPlatform.buildRustPackage (
      {
        pname = crate.name;
        inherit version src cargoLock;
        cargoBuildFlags = [
          "-p"
          crate.name
        ];
        cargoTestFlags = [
          "-p"
          crate.name
        ];
        nativeBuildInputs = [ pkgs.makeWrapper ] ++ (extra.nativeBuildInputs or [ ]);
        nativeCheckInputs = [ pkgs.git ];
        preCheck = ''
          export HOME=$TMPDIR
          git config --global user.email test@example.org
          git config --global user.name test
          git config --global init.defaultBranch main
        '';
        postInstall = extra.postInstall or "";
        postFixup = (extra.postFixup or "") + ''
          for bin in $out/bin/*; do
            wrapProgram "$bin" \
              --suffix PATH : ${runtimePath}:${systemPath} ${extra.wrapArgs or ""}
          done
        '';
        meta = {
          inherit (crate) description;
          homepage = cargoToml.workspace.package.repository;
          license = lib.licenses.gpl3Plus;
          mainProgram = lib.head crate.bins;
          platforms = lib.platforms.linux;
        };
      }
      // lib.optionalAttrs (extra ? desktopItems) { inherit (extra) desktopItems; }
    );

  tools = lib.listToAttrs (map (c: lib.nameValuePair c.name (mkTool c)) discovery.tools);

  default = pkgs.symlinkJoin {
    name = "nixos-flakes-all-${version}";
    paths = lib.attrValues tools;
    meta = {
      description = "Tous les outils de nixos-flakes";
      homepage = cargoToml.workspace.package.repository;
      license = lib.licenses.gpl3Plus;
      mainProgram = "nixos-flakes";
      platforms = lib.platforms.linux;
    };
  };

  # Dérivation de contrôle sur tout le workspace (sources + dépendances vendorées).
  workspaceCheck =
    name: extraInputs: script:
    pkgs.rustPlatform.buildRustPackage {
      pname = "nixos-flakes-${name}";
      inherit version src cargoLock;
      nativeBuildInputs = extraInputs;
      doCheck = false;
      dontCargoCheck = true;
      buildPhase = ''
        runHook preBuild
        export HOME=$TMPDIR
        ${script}
        runHook postBuild
      '';
      installPhase = "mkdir -p $out";
      dontFixup = true;
    };

  checks = {
    build = default;
    # Construction de la SPA, avec ses tests unitaires (vitest) et la vérification des types.
    inherit dashboard;
    tests = pkgs.rustPlatform.buildRustPackage {
      pname = "nixos-flakes-tests";
      inherit version src cargoLock;
      nativeCheckInputs = [ pkgs.git ];
      cargoBuildFlags = [ "--workspace" ];
      cargoTestFlags = [ "--workspace" ];
      doCheck = true;
      preCheck = ''
        export HOME=$TMPDIR
        git config --global user.email test@example.org
        git config --global user.name test
        git config --global init.defaultBranch main
      '';
      installPhase = "mkdir -p $out";
      dontFixup = true;
    };
    clippy = workspaceCheck "clippy" [ pkgs.clippy ] ''
      cargo clippy --workspace --all-targets --offline -- -D warnings
    '';
    rustfmt =
      pkgs.runCommand "nixos-flakes-rustfmt"
        {
          nativeBuildInputs = [
            pkgs.rustfmt
            pkgs.findutils
          ];
        }
        ''
          find ${src}/crates -name '*.rs' -print0 | xargs -0 rustfmt --check --edition 2021
          mkdir -p $out
        '';
  };
in
{
  packages = tools // {
    inherit default;
    nixos-flakes-dashboard = dashboard;
  };
  inherit checks;
  # Pour l'overlay : seulement les outils, sans `default`.
  inherit tools;
}
