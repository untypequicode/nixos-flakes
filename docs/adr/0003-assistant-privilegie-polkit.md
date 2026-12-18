# Assistant privilégié à verbes fixés avec une politique polkit dédiée

Les droits système passent par un assistant privilégié : le binaire du store, lancé par pkexec avec nos propres actions polkit (`apply`, `rollback`, `switch-to`, `clean`). Il n'accepte qu'une liste fermée de verbes aux arguments strictement analysés. C'est lui qui retrouve le dépôt système, à partir des défauts système et jamais de l'appelant. Il ne supprime jamais la génération active ni celle du démarrage, et lance l'activation via `systemd-run` pour qu'elle survive à la fin de la session. Une règle polkit, posée seulement si `interval` est défini, autorise l'action `apply` sans mot de passe pour `services.nixos-flakes.user`, ce qui rend possible la mise à niveau automatique depuis la session. Les autres actions utilisent `auth_admin_keep`.

## Considered Options

- **pkexec avec l'action générique** (l'ancien modèle et celui de mandara) : mot de passe à chaque fois, et impossible d'autoriser une seule action.
- **Service root permanent sur le bus système** : un processus root resterait toujours en mémoire et sa surface d'attaque serait plus grande, ce qui va contre l'objectif de légèreté.
