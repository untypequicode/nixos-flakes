// Lancement des jobs et actions courantes, partagés par les pages, la palette et les raccourcis.
import { computed } from 'vue'
import { api } from '~/utils/api'
import type { Job, JobSpec } from '~/utils/types'
import { PRIVILEGED } from '~/utils/labels'
import { useLive } from './useLive'
import { useToasts } from './useToasts'

export function useActions() {
  const live = useLive()
  const toasts = useToasts()
  const router = useRouter()

  const systemId = computed(() => live.state.status?.system_repo?.id ?? null)
  const privilegedBusy = computed(() => live.activeJobs.value.some(j => PRIVILEGED.has(j.kind)))
  const checkingAll = computed(() => live.activeJobs.value.some(j => j.kind === 'check' && !(j.spec as { repo?: string }).repo))

  /** Job actif sur un dépôt (identifiant ; absent = dépôt système). */
  function busyJob(repoId?: string | null): Job | null {
    const id = repoId ?? systemId.value
    return live.activeJobs.value.find(j => j.repo_id === id) ?? null
  }

  async function start(spec: JobSpec, opts: { open?: boolean } = {}): Promise<Job | null> {
    try {
      const { job } = await api.post<{ job: Job }>('/api/jobs', spec)
      live.upsertJob(job)
      if (opts.open) await router.push(`/jobs/${job.id}`)
      else toasts.push({ tone: 'info', title: `${job.label} lancée`, body: null, to: `/jobs/${job.id}` })
      return job
    }
    catch (e) {
      toasts.error('Impossible de lancer l\'opération', e)
      return null
    }
  }

  async function cancel(job: Job): Promise<void> {
    try {
      const r = await api.post<{ job: Job }>(`/api/jobs/${job.id}/cancel`, {})
      live.upsertJob(r.job)
    }
    catch (e) {
      toasts.error('Annulation impossible', e)
    }
  }

  async function openTerminal(repo?: string): Promise<void> {
    try {
      const r = await api.post<{ terminal: string }>('/api/open-terminal', repo ? { repo } : {})
      toasts.push({ tone: 'ok', title: 'Terminal ouvert', body: r.terminal })
    }
    catch (e) {
      toasts.error('Impossible d\'ouvrir un terminal', e)
    }
  }

  return { start, cancel, openTerminal, busyJob, privilegedBusy, checkingAll, systemId }
}
