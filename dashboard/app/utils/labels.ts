// Libellés français (vocabulaire de GLOSSARY.md).
import type { JobKind, JobState, Role, StateKind, UpgradeOutcome } from './types'

export const ROLE_LABEL: Record<Role, string> = {
  system: 'Système',
  tracked: 'Suivis',
  detected: 'Détectés',
  ignored: 'Ignorés',
}

export const ROLE_SINGULAR: Record<Role, string> = {
  system: 'Dépôt système',
  tracked: 'Dépôt suivi',
  detected: 'Dépôt détecté',
  ignored: 'Dépôt ignoré',
}

export const JOB_STATE_LABEL: Record<JobState, string> = {
  queued: 'En attente',
  running: 'En cours',
  succeeded: 'Réussi',
  failed: 'Échec',
  cancelled: 'Annulé',
  rolled_back: 'Retour arrière',
}

export const JOB_KIND_LABEL: Record<JobKind, string> = {
  check: 'Vérification',
  update: 'Mise à jour',
  commit: 'Commit',
  push: 'Envoi',
  fetch: 'Récupération',
  sync: 'Synchronisation',
  apply: 'Application',
  upgrade: 'Mise à niveau',
  rollback: 'Retour arrière',
  switch_to: 'Changement de génération',
  clean: 'Nettoyage',
  pkg_add: 'Ajout de paquet',
  pkg_remove: 'Retrait de paquet',
  pkg_move: 'Déplacement de paquet',
}

export const ORIGIN_LABEL: Record<string, string> = {
  dashboard: 'tableau de bord',
  cli: 'CLI',
  tray: 'icône d\'état',
}

export const OUTCOME_LABEL: Record<UpgradeOutcome, string> = {
  up_to_date: 'Déjà à jour',
  applied: 'Appliquée',
  rolled_back: 'Retour arrière',
  failed: 'Échec',
}

export const SOURCE_LABEL: Record<string, string> = {
  'user': 'choisi dans l\'interface',
  'env': 'variable NIXOS_FLAKES_SYSTEM_REPO',
  'system-default': 'configuration NixOS (flakePath)',
  'legacy': '/etc/nixos (par défaut)',
}

/** Ton visuel d'un état : couleurs cohérentes avec l'icône d'état. */
export type Tone = 'ok' | 'warn' | 'error' | 'info' | 'neutral'

export function stateTone(s: StateKind): Tone {
  return s === 'up_to_date' ? 'ok' : s === 'updates' ? 'warn' : s === 'error' ? 'error' : 'neutral'
}

export function jobTone(s: JobState): Tone {
  switch (s) {
    case 'succeeded': return 'ok'
    case 'failed': return 'error'
    case 'rolled_back': return 'warn'
    case 'running': return 'info'
    default: return 'neutral'
  }
}

export function outcomeTone(o: UpgradeOutcome): Tone {
  return o === 'failed' ? 'error' : o === 'rolled_back' ? 'warn' : 'ok'
}

export const isActive = (s: JobState): boolean => s === 'queued' || s === 'running'

/** Jobs qui demandent les droits système (sérialisés par le démon). */
export const PRIVILEGED: ReadonlySet<JobKind> = new Set(['apply', 'upgrade', 'rollback', 'switch_to', 'clean'])

/** Libellé court de l'état global (même texte que l'icône d'état). */
export function stateText(s: { state: StateKind, updates: number, checking: boolean }): string {
  if (s.checking && s.state === 'unknown') return 'Vérification…'
  switch (s.state) {
    case 'up_to_date': return 'À jour'
    case 'updates': return s.updates > 1 ? `${s.updates} mises à jour` : '1 mise à jour'
    case 'error': return 'Erreur'
    default: return 'Pas encore vérifié'
  }
}
