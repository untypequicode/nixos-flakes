// Réducteur pur des événements SSE du démon (`GET /api/events`) : testable sans navigateur.
import type { DaemonStatus, Job, Repo, StatusResponse } from './types'
import { isActive } from './labels'

export type Connection = 'connecting' | 'open' | 'down' | 'unauthorized'

export interface LiveState {
  connection: Connection
  status: StatusResponse | null
  repos: Repo[] | null
  reposError: string | null
  /** Jobs connus, par identifiant (actifs et récents). */
  jobs: Record<string, Job>
  /** Compteurs incrémentés pour signaler aux vues de relire. */
  reposVersion: number
  repoVersions: Record<string, number>
  generationsVersion: number
}

export function initialState(): LiveState {
  return {
    connection: 'connecting',
    status: null,
    repos: null,
    reposError: null,
    jobs: {},
    reposVersion: 0,
    repoVersions: {},
    generationsVersion: 0,
  }
}

export interface LogEvent {
  job: string
  start: number
  lines: string[]
}

/** Effet demandé par un événement, exécuté par le composable. */
export type Effect =
  | { type: 'refetch-all' }
  | { type: 'refetch-repos' }
  | { type: 'log', event: LogEvent }
  | { type: 'job-finished', job: Job }
  | null

const MAX_FINISHED = 100

/** Applique un événement SSE ; mute `s` et renvoie l'effet éventuel. */
export function applyEvent(s: LiveState, name: string, data: unknown): Effect {
  switch (name) {
    case 'status': {
      if (s.status) s.status.daemon = data as DaemonStatus
      return null
    }
    case 'repos': {
      const ids = (data as { ids?: string[] }).ids ?? []
      s.reposVersion++
      for (const id of ids) s.repoVersions[id] = (s.repoVersions[id] ?? 0) + 1
      return { type: 'refetch-repos' }
    }
    case 'job': {
      const job = data as Job
      const prev = s.jobs[job.id]
      s.jobs[job.id] = job
      syncActive(s, job)
      pruneJobs(s)
      if (prev && isActive(prev.state) && !isActive(job.state)) return { type: 'job-finished', job }
      return null
    }
    case 'log':
      return { type: 'log', event: data as LogEvent }
    case 'generations':
      s.generationsVersion++
      return null
    case 'resync':
      return { type: 'refetch-all' }
    default:
      return null
  }
}

/** Tient à jour la liste des jobs actifs de `status` (et le job actif des dépôts). */
function syncActive(s: LiveState, job: Job): void {
  if (s.status) {
    const others = s.status.jobs.filter(j => j.id !== job.id)
    s.status.jobs = isActive(job.state) ? [...others, job] : others
  }
  if (s.repos && job.repo_id) {
    const r = s.repos.find(x => x.id === job.repo_id)
    if (r) {
      if (isActive(job.state)) r.job = job.id
      else if (r.job === job.id) r.job = null
    }
  }
}

/** Garde tous les jobs actifs et les `MAX_FINISHED` terminés les plus récents. */
export function pruneJobs(s: LiveState): void {
  const finished = Object.values(s.jobs).filter(j => !isActive(j.state))
  if (finished.length <= MAX_FINISHED) return
  finished.sort((a, b) => b.created_at - a.created_at || b.id.localeCompare(a.id))
  for (const j of finished.slice(MAX_FINISHED)) delete s.jobs[j.id]
}

/** Jobs triés du plus récent au plus ancien. */
export function sortedJobs(s: LiveState): Job[] {
  return Object.values(s.jobs).sort((a, b) => b.created_at - a.created_at || b.id.localeCompare(a.id))
}

/** Délai de reconnexion (ms) : 1 s, 2 s, 4 s… plafonné à 30 s. */
export function backoff(attempt: number): number {
  return Math.min(30_000, 1000 * 2 ** Math.max(0, attempt))
}

/** Remplace l'ensemble des jobs par une liste relue (`GET /api/jobs`). */
export function replaceJobs(s: LiveState, jobs: Job[]): void {
  const next: Record<string, Job> = {}
  for (const j of jobs) next[j.id] = j
  s.jobs = next
  pruneJobs(s)
}
