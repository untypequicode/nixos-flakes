// Message de commit de flake.lock, identique à `git::lock_commit_message` du cœur.
import type { Change } from './types'

const short = (r: string | null) => (r ? r.slice(0, 7) : '?')

export function lockCommitMessage(changes: Change[]): string {
  const title = 'flake.lock: update inputs'
  if (!changes.length) return title
  const body = changes.map((c) => {
    if (c.old_rev === null && c.new_rev !== null) return `- ${c.name}: added ${short(c.new_rev)}`
    if (c.old_rev !== null && c.new_rev === null) return `- ${c.name}: removed (was ${short(c.old_rev)})`
    return `- ${c.name}: ${short(c.old_rev)} -> ${short(c.new_rev)}`
  })
  return `${title}\n\n${body.join('\n')}`
}

/** Raisons pour lesquelles `Synchroniser` (pull --ff-only) serait refusé, d'après l'état connu. */
export function syncRefusal(s: { upstream: string | null, ahead: number, behind: number, dirty: string[] } | null): string | null {
  if (!s) return null
  if (!s.upstream) return 'Pas de branche amont configurée (git branch --set-upstream-to).'
  if (s.dirty.length) return 'L\'arbre de travail contient des modifications non commitées.'
  if (s.ahead && s.behind) return 'Les historiques ont divergé : une avance rapide est impossible.'
  return null
}
