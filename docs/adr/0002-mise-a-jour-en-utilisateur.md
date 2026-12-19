# Mise à jour en utilisateur, seule l'application passe en root

Toutes les opérations sur le dépôt (mise à jour de `flake.lock`, commits, synchronisation) tournent en utilisateur dans le démon, avec son agent SSH et son jeton GitHub. Seules l'application, le retour arrière, le changement de génération et le nettoyage demandent les droits système. La mise à niveau automatique devient donc un minuteur **utilisateur** (`Persistent=true`, sans linger) au lieu d'un service root.

## Considered Options

- **Service root (l'ancien modèle)** : rejeté. Il imposait de rendre `flake.lock` et `.git` à leur propriétaire après chaque exécution, un `safe.directory` pour root, et un accès SSH de root à GitHub pour les inputs privés en `git+ssh`, que `githubTokenFile` ne couvre pas.

## Consequences

La mise à niveau automatique ne s'exécute que lorsqu'une session est ouverte ; si elle a été manquée, elle se rattrape à l'ouverture suivante. Le propriétaire du dépôt système doit pouvoir écrire dans son dossier, ce que `doctor` vérifie (sur nixcool, le masque d'ACL `r-x` de `/etc/nixos` empêchait toute écriture par fichier temporaire puis renommage).
