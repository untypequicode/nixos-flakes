# Tableau de bord : SPA Nuxt générée en statique (`pnpm generate` → .output/public).
# Aucun Node à l'exécution : le démon sert ces fichiers (NIXOS_FLAKES_DASHBOARD_DIR).
{
  pkgs,
  root ? ../.,
  version,
}:
let
  inherit (pkgs) lib;
  pnpm = pkgs.pnpm_10;
  src = lib.fileset.toSource {
    root = root + "/dashboard";
    fileset = lib.fileset.difference (root + "/dashboard") (
      lib.fileset.unions [
        (lib.fileset.maybeMissing (root + "/dashboard/node_modules"))
        (lib.fileset.maybeMissing (root + "/dashboard/.nuxt"))
        (lib.fileset.maybeMissing (root + "/dashboard/.output"))
        (lib.fileset.maybeMissing (root + "/dashboard/.data"))
      ]
    );
  };
in
pkgs.stdenvNoCC.mkDerivation (finalAttrs: {
  pname = "nixos-flakes-dashboard";
  inherit version src;

  pnpmDeps = pkgs.fetchPnpmDeps {
    inherit (finalAttrs) pname version src;
    inherit pnpm;
    fetcherVersion = 3;
    hash = "sha256-gdnB9LxErRRKR725W3uk01dVXQzLTOfRYJcTzl95Q1E=";
  };

  nativeBuildInputs = [
    pkgs.nodejs_22
    pnpm
    pkgs.pnpmConfigHook
  ];

  env.NUXT_TELEMETRY_DISABLED = "1";

  buildPhase = ''
    runHook preBuild
    pnpm generate
    runHook postBuild
  '';

  # Tests unitaires (réducteur SSE, journal, résumé d'échec, mise en forme) et types.
  doCheck = true;
  checkPhase = ''
    runHook preCheck
    pnpm test
    pnpm typecheck
    runHook postCheck
  '';

  installPhase = ''
    runHook preInstall
    cp -r .output/public $out
    test -f $out/index.html
    runHook postInstall
  '';

  meta = {
    description = "Tableau de bord web de nixos-flakes (fichiers statiques servis par le démon)";
    license = lib.licenses.gpl3Plus;
    platforms = lib.platforms.linux;
  };
})
