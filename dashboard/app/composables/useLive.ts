// État vivant du tableau de bord : un seul EventSource('/api/events'), reconnexion avec
// délai croissant, relecture complète de l'état à chaque (re)connexion et sur `resync`.
import { reactive, ref, computed } from 'vue'
import { api, setApiHooks, ApiError, errorText } from '~/utils/api'
import { applyEvent, backoff, initialState, replaceJobs, sortedJobs } from '~/utils/live'
import type { LiveState, LogEvent } from '~/utils/live'
import type { Job, Repo, StatusResponse } from '~/utils/types'
import { isActive } from '~/utils/labels'
import { useToasts } from './useToasts'

const state = reactive<LiveState>(initialState())
const now = ref(Date.now() / 1000)
const logListeners = new Map<string, Set<(e: LogEvent) => void>>()
const finishListeners = new Set<(j: Job) => void>()

let source: EventSource | null = null
let attempt = 0
let retryTimer: ReturnType<typeof setTimeout> | null = null
let reposTimer: ReturnType<typeof setTimeout> | null = null
let started = false

async function fetchStatus(): Promise<void> {
  state.status = await api.get<StatusResponse>('/api/status')
}

async function fetchRepos(): Promise<void> {
  try {
    const r = await api.get<{ repos: Repo[] }>('/api/repos')
    state.repos = r.repos
    state.reposError = null
  }
  catch (e) {
    if (!(e instanceof ApiError && e.status === 401)) state.reposError = errorText(e)
  }
}

async function fetchJobs(): Promise<void> {
  const r = await api.get<{ jobs: Job[] }>('/api/jobs')
  replaceJobs(state, r.jobs)
}

async function refetchAll(): Promise<void> {
  await Promise.allSettled([fetchStatus(), fetchRepos(), fetchJobs()])
  state.reposVersion++
  state.generationsVersion++
}

function scheduleRepos(): void {
  if (reposTimer) return
  reposTimer = setTimeout(() => {
    reposTimer = null
    void fetchRepos()
  }, 150)
}

function onEvent(name: string, raw: string): void {
  let data: unknown = {}
  try {
    data = raw ? JSON.parse(raw) : {}
  }
  catch {
    return
  }
  const effect = applyEvent(state, name, data)
  if (!effect) return
  switch (effect.type) {
    case 'refetch-all': void refetchAll(); break
    case 'refetch-repos': scheduleRepos(); break
    case 'log': logListeners.get(effect.event.job)?.forEach(cb => cb(effect.event)); break
    case 'job-finished':
      finishListeners.forEach(cb => cb(effect.job))
      if (effect.job.kind !== 'check') void fetchStatus().catch(() => {})
      break
  }
}

const EVENTS = ['status', 'repos', 'job', 'log', 'generations', 'resync'] as const

function connect(): void {
  if (state.connection === 'unauthorized') return
  source?.close()
  const es = new EventSource('/api/events', { withCredentials: true })
  source = es
  for (const name of EVENTS) es.addEventListener(name, e => onEvent(name, (e as MessageEvent<string>).data))
  es.onopen = () => {
    attempt = 0
    state.connection = 'open'
    void refetchAll()
  }
  es.onerror = () => {
    es.close()
    if (source === es) source = null
    void probe()
  }
}

/** Après une coupure : session expirée (401) ou démon injoignable ? */
async function probe(): Promise<void> {
  try {
    await fetchStatus()
    // Le démon répond : le flux reprendra au prochain essai.
    if (state.connection === 'down') state.connection = 'connecting'
  }
  catch (e) {
    if (e instanceof ApiError && e.status === 401) {
      state.connection = 'unauthorized'
      return
    }
    state.connection = 'down'
  }
  if (retryTimer) clearTimeout(retryTimer)
  retryTimer = setTimeout(connect, backoff(attempt++))
}

function start(): void {
  if (started || typeof window === 'undefined') return
  started = true
  setApiHooks({
    onUnauthorized: () => {
      state.connection = 'unauthorized'
      source?.close()
    },
    onUnreachable: () => {
      if (state.connection === 'open') state.connection = 'down'
    },
  })
  connect()
  setInterval(() => (now.value = Date.now() / 1000), 15_000)
  // Prochaine exécution du minuteur, horodatages : relus chaque minute.
  setInterval(() => {
    if (state.connection === 'open') void fetchStatus().catch(() => {})
  }, 60_000)
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && state.connection === 'down') {
      if (retryTimer) clearTimeout(retryTimer)
      attempt = 0
      connect()
    }
  })
  const toasts = useToasts()
  finishListeners.add((job) => {
    if (job.state === 'succeeded' && job.kind === 'check') return
    const tone = job.state === 'succeeded' ? 'ok' : job.state === 'cancelled' ? 'neutral' : job.state === 'rolled_back' ? 'warn' : 'error'
    toasts.push({
      tone,
      title: `${job.label} : ${job.state === 'succeeded' ? 'terminé' : job.state === 'cancelled' ? 'annulé' : job.state === 'rolled_back' ? 'retour arrière' : 'échec'}`,
      body: job.state === 'succeeded' ? job.summary : job.error,
      to: `/jobs/${job.id}`,
    })
  })
}

export function useLive() {
  start()
  return {
    state,
    now,
    jobs: computed(() => sortedJobs(state)),
    activeJobs: computed(() => sortedJobs(state).filter(j => isActive(j.state))),
    systemRepo: computed(() => {
      const id = state.status?.system_repo?.id
      return id ? state.repos?.find(r => r.id === id) ?? null : null
    }),
    refetchAll,
    fetchStatus,
    fetchRepos,
    /** Abonnement aux lignes de journal d'un job ; renvoie la fonction de désabonnement. */
    onLog(jobId: string, cb: (e: LogEvent) => void): () => void {
      let set = logListeners.get(jobId)
      if (!set) logListeners.set(jobId, (set = new Set()))
      set.add(cb)
      return () => {
        set.delete(cb)
        if (!set.size) logListeners.delete(jobId)
      }
    },
    /** Retient un job renvoyé par l'API (création, annulation) avant son événement SSE. */
    upsertJob(job: Job): void {
      applyEvent(state, 'job', job)
    },
    retry(): void {
      attempt = 0
      if (retryTimer) clearTimeout(retryTimer)
      state.connection = 'connecting'
      connect()
    },
  }
}
