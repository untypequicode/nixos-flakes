<script setup lang="ts">
// Journal vivant d'un job : relu par `?since=N`, complété par les événements SSE `log`,
// borné à l'affichage ; défilement automatique suspendu dès que l'on remonte.
import { api } from '~/utils/api'
import type { Job, JobLog } from '~/utils/types'
import IconCopy from '~icons/lucide/copy'
import IconDownload from '~icons/lucide/file-down'
import IconFollow from '~icons/lucide/arrow-down-to-line'
import { isTyping } from '~/composables/useShortcuts'

const props = defineProps<{ job: Job }>()
const emit = defineEmits<{ lines: [string[]] }>()
const live = useLive()
const toasts = useToasts()

const SHOWN = 2000
const ring = new LogRing(5000)
const version = ref(0)
const loading = ref(true)
const error = ref<string | null>(null)
const follow = ref(true)
const box = ref<HTMLElement | null>(null)
let fetching = false

const shown = computed(() => {
  void version.value
  const lines = ring.lines
  const start = Math.max(0, lines.length - SHOWN)
  return { lines: lines.slice(start), first: ring.first + start, hidden: ring.first + start }
})

function bump() {
  version.value++
  emit('lines', ring.lines)
  if (follow.value) nextTick(scrollToEnd)
}

async function load(since: number, full: boolean) {
  if (fetching) return
  fetching = true
  try {
    const r = await api.get<{ job: Job, log: JobLog }>(`/api/jobs/${props.job.id}?since=${since}`)
    if (full) ring.reset(r.log.start, r.log.lines, since)
    else ring.fill(r.log.start, r.log.lines)
    live.upsertJob(r.job)
    error.value = null
    bump()
  }
  catch (e) {
    error.value = errorText(e)
  }
  finally {
    fetching = false
    loading.value = false
  }
}

let off: (() => void) | null = null
function subscribe() {
  off?.()
  off = live.onLog(props.job.id, (e) => {
    if (ring.append(e.start, e.lines) === 'gap') void load(ring.next, false)
    else bump()
  })
}

watch(() => props.job.id, () => {
  loading.value = true
  ring.reset(0, [])
  follow.value = true
  subscribe()
  void load(0, true)
}, { immediate: true })

// Reconnexion du flux : rattraper les lignes manquées.
watch(() => live.state.connection, (c, prev) => {
  if (c === 'open' && prev !== 'open' && !loading.value) void load(ring.next, false)
})
// Fin du job : dernières lignes éventuelles.
watch(() => props.job.state, (s, prev) => {
  if (prev && s !== prev && !['queued', 'running'].includes(s)) setTimeout(() => void load(ring.next, false), 250)
})
onBeforeUnmount(() => off?.())

function atBottom(el: HTMLElement) {
  return el.scrollHeight - el.scrollTop - el.clientHeight < 24
}
function onScroll() {
  if (box.value) follow.value = atBottom(box.value)
}
function scrollToEnd() {
  const el = box.value
  if (el) el.scrollTop = el.scrollHeight
}
function resume() {
  follow.value = true
  scrollToEnd()
}

async function copy() {
  try {
    await navigator.clipboard.writeText(ring.text)
    toasts.push({ tone: 'ok', title: 'Journal copié', body: plural(ring.lines.length, 'ligne', 'lignes') })
  }
  catch {
    toasts.push({ tone: 'error', title: 'Copie impossible', body: 'Le presse-papiers est indisponible : téléchargez le journal.' })
  }
}

function lineClass(l: string) {
  if (/^\s*(error|erreur)\b/i.test(l)) return 'text-err-text'
  if (/^\s*(warning|avertissement)\b/i.test(l)) return 'text-warn-text'
  if (/^(==>|»|▸)/.test(l)) return 'text-accent-text'
  return ''
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'f' && !e.ctrlKey && !e.metaKey && !isTyping(e.target) && !document.querySelector('[role="dialog"]')) resume()
}
onMounted(() => window.addEventListener('keydown', onKey))
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
</script>

<template>
  <section class="panel flex min-h-0 flex-col overflow-hidden" aria-labelledby="journal-titre">
    <div class="panel-head">
      <h2 id="journal-titre" class="panel-title">
        Journal
      </h2>
      <span class="tnum text-xs text-subtle">{{ plural(job.log_lines, 'ligne', 'lignes') }}</span>
      <span class="flex-1" />
      <button v-if="!follow" type="button" class="btn btn-sm" @click="resume">
        <IconFollow />Suivre <kbd class="kbd">F</kbd>
      </button>
      <UiTip text="Copier le journal">
        <button type="button" class="btn btn-ghost btn-sm btn-icon" aria-label="Copier le journal" :disabled="!ring.lines.length" @click="copy">
          <IconCopy />
        </button>
      </UiTip>
      <UiTip text="Télécharger le journal complet">
        <a :href="`/api/jobs/${job.id}/log`" :download="`nixos-flakes-${job.id}.log`" class="btn btn-ghost btn-sm btn-icon" aria-label="Télécharger le journal complet">
          <IconDownload />
        </a>
      </UiTip>
    </div>
    <div
      ref="box"
      class="mono relative max-h-[min(60vh,560px)] min-h-28 overflow-auto bg-log px-0 py-2 text-[12px] leading-[19px]"
      role="log"
      aria-live="off"
      tabindex="0"
      aria-label="Journal du job"
      @scroll.passive="onScroll"
    >
      <div v-if="loading" class="grid gap-2 px-4 py-2">
        <div v-for="i in 6" :key="i" class="skeleton h-3" :style="{ width: `${40 + ((i * 37) % 50)}%` }" />
      </div>
      <p v-else-if="error" class="px-4 py-2 text-err-text">
        {{ error }}
      </p>
      <p v-else-if="!shown.lines.length" class="px-4 py-2 font-sans text-sm text-muted">
        {{ job.state === 'queued' ? 'En attente : le journal commencera au démarrage du job.' : 'Aucune ligne pour l\'instant.' }}
      </p>
      <template v-else>
        <p v-if="shown.hidden > 0" class="px-4 pb-2 font-sans text-xs text-subtle">
          {{ plural(shown.hidden, 'ligne plus ancienne masquée', 'lignes plus anciennes masquées') }} : téléchargez le journal complet.
        </p>
        <div class="grid min-w-max grid-cols-[auto_1fr]">
          <template v-for="(l, i) in shown.lines" :key="shown.first + i">
            <span class="select-none pl-4 pr-3 text-right text-subtle/70 tnum">{{ shown.first + i + 1 }}</span>
            <span class="whitespace-pre pr-4" :class="lineClass(l)">{{ l || ' ' }}</span>
          </template>
        </div>
      </template>
    </div>
  </section>
</template>
