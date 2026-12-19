# Test d'intégration NixOS (machine virtuelle) : module, polkit, assistant privilégié, démon et
# API HTTP sur un vrai système. Script : nix/vm-test.py. `nix build .#checks.x86_64-linux.vm -L`.
{
  pkgs,
  self,
}:
let
  system = pkgs.stdenv.hostPlatform.system;
  package = self.packages.${system}.nixos-flakes;
in
pkgs.testers.runNixOSTest {
  name = "nixos-flakes-vm";

  nodes.machine =
    { lib, pkgs, ... }:
    {
      imports = [ self.nixosModules.nixos-flakes ];

      services.nixos-flakes = {
        enable = true;
        user = "alice";
        interval = "daily";
        systemRepo.owner = "alice";
      };

      # Pas de session graphique : le gestionnaire systemd d'alice tourne dès le démarrage
      # (linger). Le démon et la mise à niveau automatique sont lancés comme de vrais services
      # utilisateur (`systemctl --user start`), sans session logind ni terminal.
      users.users.alice = {
        isNormalUser = true;
        uid = 1000;
        linger = true;
      };

      # Deux systèmes complets, avec l'instrumentation du test : le système démarré (marqueur A)
      # et sa spécialisation (marqueur B), construite avec lui. Le dépôt système du test enveloppe
      # la spécialisation (voir vm-test.py).
      environment.etc."nixos-flakes-marker".text = lib.mkDefault "A";
      specialisation.marker.configuration = {
        environment.etc."nixos-flakes-marker".text = "B";
      };
      system.switch.enable = true;
      # Démarrage direct sur le noyau : pas de chargeur à installer (`switch` et `boot` de
      # l'assistant n'écrivent alors que le profil).
      boot.loader.grub.enable = false;

      # Hors ligne : le dépôt système du test construit une enveloppe triviale dont le
      # constructeur est le bash du système (chemin hors store, d'où l'absence de bac à sable).
      nix.settings = {
        sandbox = false;
        experimental-features = [
          "nix-command"
          "flakes"
        ];
        substituters = lib.mkForce [ ];
      };

      environment.systemPackages = [
        pkgs.curl
        pkgs.jq
        pkgs.acl
      ];

      virtualisation.memorySize = 2048;
    };

  testScript = ''
    HELPER = "${package}/libexec/nixos-flakes-helper"
    PACKAGE = "${package}"
    SYSTEM = "${system}"
  ''
  + builtins.readFile ./vm-test.py;
}
