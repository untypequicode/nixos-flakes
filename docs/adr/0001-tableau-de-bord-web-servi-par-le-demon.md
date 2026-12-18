# Tableau de bord web servi par le démon, à la place d'une GUI native

La GUI iced représentait l'essentiel du code Rust à maintenir. Elle est remplacée par un tableau de bord web : une SPA Nuxt générée en statique (`ssr: false`, `nuxt generate`), servie par le démon sur `127.0.0.1` et ouverte dans le navigateur par défaut (`nixos-flakes open`, entrée de bureau, icône d'état). Il n'y a pas de Node à l'exécution. Le démon expose une seule API (REST pour les actions, SSE pour l'état et les journaux), utilisée à la fois par le tableau de bord et par la CLI. D-Bus ne sert plus qu'à l'icône d'état et à garantir l'instance unique.

## Considered Options

- **Astro avec des îlots** : bundle plus léger, mais chaque page est un rechargement complet qui coupe le flux SSE et l'état des jobs. Or tout le tableau de bord est vivant.
- **Nitro sous Node** : un second processus à faire tourner, rejeté.
- **Terminal intégré dans le navigateur** : rejeté, car il exposerait un shell sur un port HTTP. Il est remplacé par « Ouvrir un terminal » (`xdg-terminal-exec` / `$TERMINAL`).

## Consequences

Le serveur local doit se protéger lui-même : écoute sur 127.0.0.1 seulement, jeton aléatoire par démarrage dans `$XDG_RUNTIME_DIR` (0600) échangé contre un cookie `HttpOnly; SameSite=Strict`, vérification de `Host` et `Origin` contre le rebinding DNS. Le tableau de bord ne doit pas dépendre de l'icône d'état pour s'ouvrir, puisque GNOME n'a de zone de notification qu'avec AppIndicator.
