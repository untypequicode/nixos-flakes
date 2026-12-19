<script setup lang="ts">
import { api } from '~/utils/api'
import type { Change, Job, JobLog } from '~/utils/types'
import { JOB_STATE_LABEL, ORIGIN_LABEL, PRIVILEGED, isActive, jobTone } from '~/utils/labels'
import IconBack from '~icons/lucide/arrow-left'
import IconStop from '~icons/lucide/square'
import IconRetry from '~icons/lucide/rotate-ccw'
import IconShield from '~icons/lucide/shield-check'
import IconCopy from '~icons/lucide/copy'

const route = useRoute()
const id = computed(() => String(route.params.id))
const live = useLive()
const actions = useActions()
const toasts = useToasts()

// Le job : état vivant s'il est connu, sinon relu (job ancien, page ouverte par un lien).
const fetched = useResource(
  async signal => (await api.get<{ job: Job, log: JobLog }>(`/api/jobs/${id.value}?since=999999999`, signal)).job,
  [id],
)
watch(fetched.data, j => j && live.upsertJob(j))
const job = computed(() => live.state.jobs[id.value] ?? fetched.data.value)
useHead(() => ({ title: `${job.value?.label ?? 'Job'} · Gestion des flakes` }))

const lines = shallowRef<string[]>([])
const active = computed(() => !!job.value && isActive(job.value.state))
const failed = computed(() => job.value?.state === 'failed' || job.value?.state === 'rolled_back')
const failure = computed(() => (job.value && failed.value ? summarizeFailure(lines.value, job.value.error, job.value.piste) : null))

const elapsed = computed(() => {
  const j = job.value
  if (!j) return ''
  const start = j.started_at ?? j.created_at
  return formatDuration((j.finished_at ?? live.now.value) - start)
})

// Résultats par type de job.
const result = computed(() => job.value?.result ?? null)
const changes = computed(() => (result.value as { changes?: Change[] } | null)?.changes ?? null)
const checkRepos = computed(() => (job.value?.kind === 'check' ? (result.value as { repos?: { id: string, path: string, updates: Change[] | null, error: string | null }[] } | null)?.repos ?? null : null))
const deleted = computed(() => (result.value as { deleted?: number[] } | null)?.deleted ?? null)
const files = computed(() => (result.value as { files?: string[] } | null)?.files ?? null)

const canRetry = computed(() => !!job.value && !active.value && job.value.state !== 'succeeded' && !['commit', 'pkg_add', 'pkg_remove', 'pkg_move'].includes(job.value.kind))
async function retry() {
  if (job.value) await actions.start(job.value.spec, { open: true })
}

async function copyFix(code: string) {
  try {
    await navigator.clipboard.writeText(code)
    toasts.push({ tone: 'ok', title: 'Extrait copié' })
  }
  catch {
    toasts.push({ tone: 'error', title: 'Copie impossible' })
  }
}
</script>

<template>
  <div>
    <NuxtLink to="/jobs" class="mb-3 inline-flex items-center gap-1.5 text-sm text-muted hover:text-fg">
      <IconBack class="size-3.5" aria-hidden="true" />Jobs
    </NuxtLink>

    <ErrorNote v-if="fetched.error.value && !job" :message="fetched.error.value" :piste="fetched.piste.value ?? 'Les jobs terminés sont gardés jusqu\'au redémarrage du démon (100 au plus).'" />
    <div v-else-if="!job" aria-busy="true">
      <div class="skeleton h-6 w-64" />
      <div class="panel mt-6 h-80" />
    </div>

    <template v-else>
      <PageHeader :title="job.label">
        <template #subtitle>
          <span class="flex flex-wrap items-center gap-x-2 gap-y-1">
            <Badge :tone="jobTone(job.state)" dot>{{ JOB_STATE_LABEL[job.state] }}</Badge>
            <span v-if="job.repo" class="mono truncate" :title="job.repo">{{ tildify(job.repo) }}</span>
            <span class="text-subtle">·</span>
            <span :title="formatFull(job.created_at)">lancé {{ relativeTime(job.created_at, live.now.value) }} depuis {{ ORIGIN_LABEL[job.origin] ?? job.origin }}</span>
            <span class="text-subtle">·</span>
            <span class="tnum">{{ elapsed }}</span>
            <span v-if="PRIVILEGED.has(job.kind)" class="inline-flex items-center gap-1 text-subtle"><IconShield class="size-3.5" aria-hidden="true" />droits système</span>
          </span>
        </template>
        <template #actions>
          <button v-if="active" type="button" class="btn" :disabled="!job.cancellable || job.cancel_requested" :title="job.cancellable ? undefined : 'Cette étape ne peut pas être interrompue'" @click="actions.cancel(job)">
            <IconStop />{{ job.cancel_requested ? 'Annulation…' : 'Annuler' }}
          </button>
          <button v-if="canRetry" type="button" class="btn" @click="retry">
            <IconRetry />Relancer
          </button>
        </template>
      </PageHeader>

      <div class="grid grid-cols-[minmax(0,1fr)] gap-4">
        <!-- Progression -->
        <section v-if="active" class="panel px-4 py-3.5" aria-label="Progression">
          <div class="mb-2 flex flex-wrap items-baseline gap-x-3 gap-y-1">
            <span class="text-sm font-medium">{{ job.state === 'queued' ? 'En attente' : (job.progress.phase ?? 'En cours') }}</span>
            <span v-if="job.progress.percent !== null" class="tnum text-sm text-muted">{{ clampPercent(job.progress.percent) }} %</span>
            <span v-if="job.progress.detail" class="text-sm text-muted">{{ job.progress.detail }}</span>
          </div>
          <ProgressBar :percent="job.state === 'queued' ? 0 : job.progress.percent" :label="job.label" />
          <p v-if="job.progress.current" class="mono mt-2 truncate text-xs text-subtle" :title="job.progress.current">
            {{ storeName(job.progress.current) }}
          </p>
          <p v-if="job.state === 'queued'" class="mt-2 text-xs text-muted">
            Une autre opération privilégiée est en cours : ce job démarrera ensuite.
          </p>
          <p v-if="job.cancel_requested" class="mt-2 text-xs text-warn-text">
            Annulation demandée{{ job.kind === 'upgrade' ? ' : flake.lock sera restauré' : '' }}.
          </p>
        </section>

        <!-- Échec -->
        <section v-if="failure" class="panel overflow-hidden border-[color-mix(in_srgb,var(--err)_35%,var(--border))]" aria-labelledby="echec-titre">
          <div class="bg-err-soft px-4 py-3">
            <h2 id="echec-titre" class="text-sm font-semibold text-err-text [overflow-wrap:anywhere]">
              {{ job.state === 'rolled_back' ? 'Retour arrière effectué · ' : '' }}{{ failure.title }}
            </h2>
            <p v-if="failure.explanation" class="mt-1 text-sm text-fg/85">
              {{ failure.explanation }}
            </p>
            <p v-if="job.state === 'rolled_back'" class="mt-1 text-sm text-muted">
              L'activation a échoué : la génération précédente a été réactivée, le système est dans son état d'avant.
            </p>
          </div>
          <div v-if="failure.fix" class="border-t border-line px-4 py-3">
            <div class="mb-1.5 flex items-center justify-between gap-2">
              <span class="text-xs font-medium text-muted">{{ failure.fix.label }}</span>
              <button type="button" class="btn btn-ghost btn-sm" @click="copyFix(failure.fix.code)">
                <IconCopy />Copier
              </button>
            </div>
            <pre class="overflow-x-auto rounded-md bg-log px-3 py-2 text-xs leading-5">{{ failure.fix.code }}</pre>
          </div>
          <div v-if="failure.lines.length" class="border-t border-line px-4 py-3">
            <div class="mb-1.5 text-xs font-medium text-muted">
              Lignes clés du journal
            </div>
            <pre class="max-h-56 overflow-auto rounded-md bg-log px-3 py-2 text-xs leading-5 text-err-text">{{ failure.lines.join('\n') }}</pre>
          </div>
          <div v-if="failure.link || (job.piste && failure.explanation !== job.piste)" class="flex flex-wrap items-center gap-3 border-t border-line px-4 py-3 text-sm">
            <span v-if="job.piste && failure.explanation !== job.piste" class="min-w-0 flex-1 text-muted">Piste : {{ job.piste }}</span>
            <NuxtLink v-if="failure.link" :to="failure.link.to" class="btn btn-sm">
              {{ failure.link.label }}
            </NuxtLink>
          </div>
        </section>

        <!-- Résultat -->
        <section v-if="job.state === 'succeeded' || (job.state === 'rolled_back' && changes?.length)" class="panel" aria-labelledby="res-titre">
          <div class="panel-head">
            <h2 id="res-titre" class="panel-title flex-1">
              Résultat
            </h2>
            <span v-if="job.finished_at" class="text-xs text-muted" :title="formatFull(job.finished_at)">{{ formatDateTime(job.finished_at) }}</span>
          </div>
          <p v-if="job.summary" class="px-4 pt-3 text-sm">
            {{ job.summary }}
          </p>
          <ul v-if="changes?.length" class="mt-2 border-t border-line">
            <li v-for="c in changes" :key="c.name" class="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-4 py-2 last:border-b-0">
              <span class="min-w-0 flex-1 truncate text-sm font-medium">{{ c.name }}</span>
              <RevChange :change="c" />
            </li>
          </ul>
          <ul v-else-if="checkRepos?.length" class="mt-2 border-t border-line">
            <li v-for="r in checkRepos" :key="r.id" class="flex items-center gap-3 border-b border-line px-4 py-2 text-sm last:border-b-0">
              <NuxtLink :to="`/depots/${r.id}`" class="mono min-w-0 flex-1 truncate hover:underline">
                {{ tildify(r.path) }}
              </NuxtLink>
              <Badge v-if="r.error" tone="error">erreur</Badge>
              <Badge v-else-if="r.updates?.length" tone="warn" class="tnum">
                {{ plural(r.updates.length, 'mise à jour', 'mises à jour') }}
              </Badge>
              <Badge v-else tone="ok">
                à jour
              </Badge>
            </li>
          </ul>
          <p v-else-if="deleted" class="px-4 py-3 text-sm text-muted">
            <template v-if="deleted.length">
              Générations supprimées : <span class="tnum text-fg">{{ deleted.join(', ') }}</span>
            </template>
            <template v-else>
              Rien à supprimer.
            </template>
          </p>
          <ul v-else-if="files?.length" class="mono px-4 py-3 text-xs">
            <li v-for="f in files" :key="f">
              {{ f }}
            </li>
          </ul>
          <div v-else class="h-3" />
        </section>

        <p v-if="job.state === 'cancelled'" class="panel px-4 py-3 text-sm text-muted">
          Job annulé{{ job.error ? ` : ${job.error}` : '' }}.
        </p>

        <LogView :job="job" @lines="l => (lines = l.slice(-400))" />
      </div>
    </template>
  </div>
</template>
