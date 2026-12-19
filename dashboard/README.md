# Tableau de bord

SPA Nuxt 4 (`ssr: false`) générée en statique et servie par le démon (`NIXOS_FLAKES_DASHBOARD_DIR`). Contrat de l'API : [docs/ARCHITECTURE.md](../docs/ARCHITECTURE.md), section « Tableau de bord ».

## Développer

```bash
nix develop            # à la racine : nodejs 22 et pnpm 10
cd dashboard
pnpm install
nixos-flakes open      # démarre le démon s'il ne tourne pas
pnpm dev               # http://localhost:3000
```

`pnpm dev` relaie `/api` vers le démon : il lit `$XDG_RUNTIME_DIR/nixos-flakes/dashboard.json` (port et jeton) au démarrage et ajoute `Authorization: Bearer` et l'`Origin` attendue. Après un redémarrage du démon, relancez `pnpm dev`. `NIXOS_FLAKES_DASHBOARD_FILE` désigne un autre fichier (démon de test).

## Vérifier

```bash
pnpm typecheck         # vue-tsc, TypeScript strict
pnpm test              # vitest : réducteur SSE, journal, résumé d'échec, mise en forme
pnpm generate          # .output/public
```

Le paquet Nix (`nix build .#nixos-flakes-dashboard`, `nix/dashboard.nix`) lance les tests et la vérification des types. Après tout changement de `pnpm-lock.yaml`, remplacez le `hash` de `fetchPnpmDeps` par celui qu'affiche l'erreur de construction.

## Règles

- Aucune ressource externe ni script en ligne (CSP `default-src 'self'`) : police auto-hébergée, icônes Lucide compilées dans le bundle (`~icons/lucide/…`), et `modules/csp.ts` déplace la configuration en ligne de Nuxt dans `/nuxt-config.js`.
- Requêtes modifiantes : toujours `Content-Type: application/json`, même sans corps (`app/utils/api.ts`).
- Vocabulaire de [GLOSSARY.md](../GLOSSARY.md), en français.

## Disposition

```text
app/assets/main.css      jetons (clair/sombre), échelle typographique, composants de base
app/utils/               logique pure et testée : types de l'API, client HTTP, réducteur SSE (live.ts),
                         journal borné (logring.ts), résumé d'échec (failure.ts), mise en forme
app/composables/         état vivant (useLive : un seul EventSource), actions, dialogues, thème, raccourcis
app/components/          primitives (UiDialog, Badge, ProgressBar…) et blocs (LogView, CommandPalette…)
app/pages/               index, depots/, jobs/, generations, paquets, reglages
modules/csp.ts           pas de script en ligne dans le HTML généré
dev-proxy.ts             relais /api de `pnpm dev`
tests/                   vitest
```
