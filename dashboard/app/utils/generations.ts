// Calculs purs sur les générations (miroir de `generations::deletable` du cœur).
import type { ClosureChange, Generation } from './types'

export type CleanPolicy = { keep: number } | { older_than_days: number }

/** Générations que le nettoyage supprimerait : jamais l'active ni celle du démarrage. */
export function deletable(gens: Generation[], policy: CleanPolicy, now: number): number[] {
  const candidates = gens.filter(g => !g.current && !g.booted).sort((a, b) => b.number - a.number)
  const out = 'keep' in policy
    ? candidates.slice(Math.max(0, policy.keep)).map(g => g.number)
    : candidates.filter(g => g.date < now - policy.older_than_days * 86_400).map(g => g.number)
  return out.sort((a, b) => a - b)
}

/** Somme des variations de taille connues. */
export function totalDelta(changes: ClosureChange[]): number {
  return changes.reduce((s, c) => s + (c.size_delta_bytes ?? 0), 0)
}

/** Liste de versions lisible (`ε` = version vide, `∅` = absent). */
export function versions(v: string[]): string {
  if (!v.length) return '∅'
  return v.map(x => x || 'ε').join(', ')
}
