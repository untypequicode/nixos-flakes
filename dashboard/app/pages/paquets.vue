<script setup lang="ts">
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSeparator, DropdownMenuTrigger } from 'reka-ui'
import { api } from '~/utils/api'
import type { JobSpec, PackageLocation, PackagesResponse, SearchResult } from '~/utils/types'
import { isActive } from '~/utils/labels'
import { packageLabel } from '~/utils/format'
import IconSearch from '~icons/lucide/search'
import IconPlus from '~icons/lucide/plus'
import IconX from '~icons/lucide/x'
import IconMove from '~icons/lucide/move-right'
import IconFile from '~icons/lucide/file-code-2'
import IconLock from '~icons/lucide/lock'
import IconPkg from '~icons/lucide/package'

useHead({ title: 'Paquets · Gestion des flakes' })

const live = useLive()
const actions = useActions()
const toasts = useToasts()

// Dépôt : système par défaut, ou un dépôt suivi.
const repoChoices = computed(() => (live.state.repos ?? []).filter(r => r.role === 'system' || r.role === 'tracked'))
const repoId = ref<string>('')
watch(() => live.state.status?.system_repo?.id, (id) => {
  if (!repoId.value && id) repoId.value = id
}, { immediate: true })

const reload = ref(0)
const res = useResource(
  async signal => api.get<PackagesResponse>(`/api/packages${repoId.value ? `?repo=${repoId.value}` : ''}`, signal),
  [repoId, reload, () => live.state.repoVersions[repoId.value]],
)
const files = computed(() => res.data.value?.files ?? [])
const writable = computed(() => files.value.flatMap(f => f.locations.filter(l => !l.read_only).map(l => ({ file: f.file, loc: l }))))
const declared = computed(() => new Set(files.value.flatMap(f => f.locations.flatMap(l => l.packages.map(p => p.name)))))
const total = computed(() => declared.value.size)

// Recherche nixpkgs (anti-rebond).
const query = ref('')
const searchEl = ref<HTMLInputElement | null>(null)
const results = ref<SearchResult[] | null>(null)
const searching = ref(false)
const searchError = ref<string | null>(null)
let timer: ReturnType<typeof setTimeout> | null = null
let seq = 0
watch(query, (q) => {
  if (timer) clearTimeout(timer)
  if (!q.trim()) {
    results.value = null
    searchError.value = null
    return
  }
  timer = setTimeout(() => void search(q.trim()), 300)
})
async function search(q: string) {
  const my = ++seq
  searching.value = true
  try {
    const r = await api.get<{ results: SearchResult[] }>(`/api/packages/search?q=${encodeURIComponent(q)}&limit=30`)
    if (my !== seq) return
    results.value = r.results
    searchError.value = null
  }
  catch (e) {
    if (my === seq) searchError.value = errorText(e)
  }
  finally {
    if (my === seq) searching.value = false
  }
}
function onKey(e: KeyboardEvent) {
  if (e.key === '/' && !(e.target instanceof HTMLInputElement) && !(e.target instanceof HTMLTextAreaElement) && !document.querySelector('[role="dialog"]')) {
    e.preventDefault()
    searchEl.value?.focus()
  }
}
onMounted(() => window.addEventListener('keydown', onKey))
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

// Aperçu puis écriture.
const preview = ref<{ spec: JobSpec, title: string, changes: { file: string, diff: string }[], nixChecked: boolean } | null>(null)
const previewOpen = ref(false)
const previewing = ref(false)
const writing = ref<string | null>(null)

async function ask(spec: JobSpec, title: string) {
  previewing.value = true
  try {
    const r = await api.post<{ changes: { file: string, diff: string }[], nix_checked: boolean }>('/api/packages/preview', spec)
    preview.value = { spec, title, changes: r.changes, nixChecked: r.nix_checked }
    previewOpen.value = true
  }
  catch (e) {
    toasts.error('Aperçu impossible', e)
  }
  finally {
    previewing.value = false
  }
}
async function write() {
  if (!preview.value) return
  const job = await actions.start(preview.value.spec)
  if (job) {
    writing.value = job.id
    previewOpen.value = false
  }
}
watch(() => (writing.value ? live.state.jobs[writing.value]?.state : null), (s) => {
  if (s && !isActive(s)) {
    writing.value = null
    reload.value++
  }
})

const repoParam = computed(() => (repoId.value && repoId.value !== live.state.status?.system_repo?.id ? { repo: repoId.value } : {}))
function add(name: string, file: string, loc: PackageLocation) {
  void ask({ kind: 'pkg_add', name, file, location: loc.id, ...repoParam.value }, `Ajouter ${name}`)
}
function remove(name: string, file: string, loc: PackageLocation) {
  void ask({ kind: 'pkg_remove', name, file, location: loc.id, ...repoParam.value }, `Retirer ${name}`)
}
function move(name: string, file: string, loc: PackageLocation, to: { file: string, loc: PackageLocation }) {
  void ask({ kind: 'pkg_move', name, from_file: file, from_location: loc.id, to_file: to.file, to_location: to.loc.id, ...repoParam.value }, `Déplacer ${name}`)
}
const locLabel = (l: PackageLocation) => l.attr_path + (l.scope ? ` (with ${l.scope})` : '')
</script>

<template>
  <div>
    <PageHeader title="Paquets">
      <template #subtitle>
        Paquets déclarés dans les fichiers de config<template v-if="res.data.value"> de <code class="text-fg">{{ tildify(res.data.value.path) }}</code></template>.
      </template>
      <template v-if="repoChoices.length > 1" #actions>
        <label class="sr-only" for="pkg-repo">Dépôt</label>
        <select id="pkg-repo" v-model="repoId" class="field h-8 w-auto min-w-48">
          <option v-for="r in repoChoices" :key="r.id" :value="r.id">
            {{ r.name }}{{ r.role === 'system' ? ' (système)' : '' }}
          </option>
        </select>
      </template>
    </PageHeader>

    <div class="grid grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-[minmax(0,1fr)_380px]">
      <!-- Paquets déclarés -->
      <section class="min-w-0" aria-labelledby="decl-titre">
        <h2 id="decl-titre" class="mb-2 flex items-center gap-2 px-1 text-xs font-medium text-muted">
          Paquets déclarés <span v-if="res.data.value" class="tnum text-subtle">{{ total }}</span>
          <span v-if="writing" class="ml-auto flex items-center gap-1.5 text-info-text"><StatusDot tone="info" pulse :size="6" />écriture…</span>
        </h2>
        <ErrorNote v-if="res.error.value && !res.data.value" :message="res.error.value" :piste="res.piste.value" :retry="res.refresh" />
        <div v-else-if="!res.data.value" class="panel grid gap-3 p-4" aria-busy="true">
          <div class="skeleton h-4 w-40" />
          <div class="flex flex-wrap gap-2">
            <div v-for="i in 10" :key="i" class="skeleton h-6" :style="{ width: `${50 + ((i * 29) % 60)}px` }" />
          </div>
        </div>
        <div v-else-if="!files.length" class="panel">
          <EmptyState title="Aucune liste de paquets trouvée" body="Aucun fichier de config de ce dépôt ne déclare environment.systemPackages, home.packages ou users.users.<nom>.packages.">
            <template #icon>
              <IconPkg />
            </template>
          </EmptyState>
        </div>
        <div v-else class="grid gap-3">
          <article v-for="f in files" :key="f.file" class="panel">
            <div class="panel-head">
              <IconFile class="size-4 text-subtle" aria-hidden="true" />
              <h3 class="mono min-w-0 flex-1 truncate text-sm font-medium">
                {{ f.file }}
              </h3>
            </div>
            <div class="divide-y divide-line">
              <div v-for="l in f.locations" :key="l.id" class="px-4 py-3">
                <div class="mb-2 flex flex-wrap items-center gap-2">
                  <code class="text-xs font-medium">{{ l.attr_path }}</code>
                  <span v-if="l.scope" class="text-xs text-subtle">with {{ l.scope }}</span>
                  <span class="tnum text-xs text-subtle">· {{ l.packages.length }}</span>
                  <UiTip v-if="l.read_only" :text="l.read_only">
                    <span class="inline-flex items-center gap-1 text-xs text-muted"><IconLock class="size-3" aria-hidden="true" />code seulement</span>
                  </UiTip>
                </div>
                <ul v-if="l.packages.length" class="flex flex-wrap gap-1.5">
                  <li v-for="p in l.packages" :key="p.name" class="group inline-flex h-7 min-w-0 max-w-full items-center gap-1 rounded-md border border-line bg-surface-2 pl-2.5 pr-1 text-xs" :class="{ 'pr-2.5': !p.simple || l.read_only }" :title="p.simple ? undefined : p.name">
                    <span class="mono truncate" :class="{ 'italic text-muted': !p.simple }">{{ packageLabel(p.name) }}</span>
                    <template v-if="!l.read_only && p.simple">
                      <DropdownMenuRoot v-if="writable.length > 1" :modal="false">
                        <DropdownMenuTrigger class="flex size-5 items-center justify-center rounded text-subtle hover:bg-surface-3 hover:text-fg" :aria-label="`Déplacer ${p.name}`">
                          <IconMove class="size-3" />
                        </DropdownMenuTrigger>
                        <DropdownMenuPortal>
                          <DropdownMenuContent align="start" :side-offset="4" class="anim-pop panel z-50 max-w-[340px] p-1 !shadow-pop">
                            <DropdownMenuLabel class="px-2.5 py-1.5 text-2xs font-medium text-subtle">
                              Déplacer vers l'emplacement
                            </DropdownMenuLabel>
                            <DropdownMenuSeparator class="my-1 h-px bg-line" />
                            <DropdownMenuItem
                              v-for="t in writable.filter(w => w.loc.id !== l.id || w.file !== f.file)"
                              :key="t.file + t.loc.id"
                              class="flex cursor-pointer flex-col items-start rounded-md px-2.5 py-1.5 text-sm outline-none data-[highlighted]:bg-surface-3"
                              @select="move(p.name, f.file, l, t)"
                            >
                              <span class="mono text-xs">{{ locLabel(t.loc) }}</span>
                              <span class="mono text-2xs text-subtle">{{ t.file }}</span>
                            </DropdownMenuItem>
                          </DropdownMenuContent>
                        </DropdownMenuPortal>
                      </DropdownMenuRoot>
                      <button type="button" class="flex size-5 items-center justify-center rounded text-subtle hover:bg-err-soft hover:text-err-text" :aria-label="`Retirer ${p.name}`" :disabled="previewing" @click="remove(p.name, f.file, l)">
                        <IconX class="size-3" />
                      </button>
                    </template>
                  </li>
                </ul>
                <p v-else class="text-xs text-subtle">
                  Liste vide.
                </p>
              </div>
            </div>
          </article>
        </div>
      </section>

      <!-- Recherche -->
      <section class="panel lg:sticky lg:top-6" aria-labelledby="search-titre">
        <div class="panel-head">
          <h2 id="search-titre" class="panel-title flex-1">
            Rechercher dans nixpkgs
          </h2>
          <kbd class="kbd">/</kbd>
        </div>
        <div class="p-3">
          <div class="relative">
            <IconSearch class="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-subtle" aria-hidden="true" />
            <input ref="searchEl" v-model="query" type="search" class="field pl-8" placeholder="ripgrep, firefox, python3Packages…" aria-label="Rechercher un paquet" autocomplete="off" spellcheck="false">
          </div>
        </div>
        <div class="max-h-[calc(100dvh-220px)] overflow-y-auto border-t border-line">
          <div v-if="searching && !results" class="grid gap-3 p-4">
            <div v-for="i in 4" :key="i" class="grid gap-1.5">
              <div class="skeleton h-4 w-32" /><div class="skeleton h-3 w-full" />
            </div>
          </div>
          <ErrorNote v-else-if="searchError" class="m-3" compact :message="searchError" piste="search.nixos.org et nix search ont échoué ; vérifiez le réseau." />
          <p v-else-if="!results" class="px-4 py-6 text-center text-sm text-muted">
            Tapez un nom ou un mot-clé pour chercher un paquet à ajouter.
          </p>
          <p v-else-if="!results.length" class="px-4 py-6 text-center text-sm text-muted">
            Aucun paquet ne correspond à « {{ query }} ».
          </p>
          <ul v-else class="divide-y divide-line" :class="searching ? 'opacity-60' : ''">
            <li v-for="r in results" :key="r.attr" class="flex items-start gap-3 px-4 py-2.5">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-baseline gap-x-2">
                  <span class="mono text-sm font-medium">{{ r.attr }}</span>
                  <span class="tnum text-xs text-subtle">{{ r.version }}</span>
                </div>
                <p v-if="r.description" class="mt-0.5 line-clamp-2 text-xs text-muted">
                  {{ r.description }}
                </p>
                <p v-if="r.from_cache" class="mt-0.5 text-2xs text-subtle">
                  depuis le cache hors ligne
                </p>
              </div>
              <Badge v-if="declared.has(r.attr)" tone="ok">
                déclaré
              </Badge>
              <DropdownMenuRoot v-else :modal="false">
                <DropdownMenuTrigger class="btn btn-sm" :disabled="!writable.length || previewing" :aria-label="`Ajouter ${r.attr}`">
                  <IconPlus />Ajouter
                </DropdownMenuTrigger>
                <DropdownMenuPortal>
                  <DropdownMenuContent align="end" :side-offset="4" class="anim-pop panel z-50 max-w-[340px] p-1 !shadow-pop">
                    <DropdownMenuLabel class="px-2.5 py-1.5 text-2xs font-medium text-subtle">
                      Ajouter à l'emplacement
                    </DropdownMenuLabel>
                    <DropdownMenuSeparator class="my-1 h-px bg-line" />
                    <DropdownMenuItem
                      v-for="t in writable"
                      :key="t.file + t.loc.id"
                      class="flex cursor-pointer flex-col items-start rounded-md px-2.5 py-1.5 outline-none data-[highlighted]:bg-surface-3"
                      @select="add(r.attr, t.file, t.loc)"
                    >
                      <span class="mono text-xs">{{ locLabel(t.loc) }}</span>
                      <span class="mono text-2xs text-subtle">{{ t.file }}</span>
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenuPortal>
              </DropdownMenuRoot>
            </li>
          </ul>
        </div>
      </section>
    </div>

    <UiDialog v-model:open="previewOpen" :title="preview?.title ?? 'Aperçu'" description="Rien n'est écrit avant confirmation." width="680px">
      <DiffPreview v-if="preview" :changes="preview.changes" :nix-checked="preview.nixChecked" />
      <template #footer>
        <button type="button" class="btn" @click="previewOpen = false">
          Annuler
        </button>
        <button type="button" class="btn btn-primary" :disabled="!!writing" @click="write">
          Écrire les modifications
        </button>
      </template>
    </UiDialog>
  </div>
</template>
