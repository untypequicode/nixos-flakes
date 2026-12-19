<script setup lang="ts">
import { api } from '~/utils/api'
import type { Change, RepoDetail } from '~/utils/types'
import { ROLE_SINGULAR } from '~/utils/labels'
import IconBack from '~icons/lucide/arrow-left'
import IconCheck from '~icons/lucide/refresh-cw'
import IconUpdate from '~icons/lucide/download'
import IconTerminal from '~icons/lucide/terminal'
import IconBranch from '~icons/lucide/git-branch'
import IconCommit from '~icons/lucide/git-commit-horizontal'
import IconPush from '~icons/lucide/upload'
import IconFetch from '~icons/lucide/arrow-down-to-line'
import IconSync from '~icons/lucide/arrow-down-up'
import IconTrack from '~icons/lucide/bookmark-plus'
import IconUntrack from '~icons/lucide/bookmark-minus'
import IconIgnore from '~icons/lucide/eye-off'
import IconSystem from '~icons/lucide/monitor-cog'
import IconInfo from '~icons/lucide/info'

const route = useRoute()
const id = computed(() => String(route.params.id))
const live = useLive()
const actions = useActions()
const roles = useRepoRoles()

const res = useResource(
  async signal => (await api.get<{ repo: RepoDetail }>(`/api/repos/${id.value}`, signal)).repo,
  [id, () => live.state.repoVersions[id.value], () => live.state.reposVersion],
)
const repo = computed(() => res.data.value)
useHead(() => ({ title: `${repo.value?.name ?? 'Dépôt'} · Gestion des flakes` }))

// Le job actif vient de l'état vivant (plus frais que la réponse REST).
const liveRepo = computed(() => live.state.repos?.find(r => r.id === id.value) ?? null)
const activeJob = computed(() => {
  const jid = liveRepo.value?.job ?? null
  return jid ? live.state.jobs[jid] ?? null : null
})
const busy = computed(() => !!activeJob.value)
const maintained = computed(() => repo.value?.role === 'system' || repo.value?.role === 'tracked')

// Lignes du tableau : inputs connus + changements de la dernière vérification.
interface Row { name: string, input: RepoDetail['inputs'][number] | null, change: Change | null }
const rows = computed<Row[]>(() => {
  const r = repo.value
  if (!r) return []
  const changes = new Map((r.updates ?? []).map(c => [c.name, c]))
  const out: Row[] = r.inputs.map(i => ({ name: i.name, input: i, change: changes.get(i.name) ?? null }))
  for (const c of r.updates ?? []) if (!r.inputs.some(i => i.name === c.name)) out.push({ name: c.name, input: null, change: c })
  return out
})
const selectable = computed(() => rows.value.filter(r => !r.input?.follows))
const selected = ref<Set<string>>(new Set())
watch(() => repo.value?.updates, (u) => {
  selected.value = new Set((u ?? []).map(c => c.name))
}, { immediate: true })
const allState = computed<boolean | 'indeterminate'>(() => {
  const n = selected.value.size
  return n === 0 ? false : n === selectable.value.length ? true : 'indeterminate'
})
function toggleAll(v: boolean | 'indeterminate') {
  selected.value = new Set(v === true ? selectable.value.map(r => r.name) : [])
}
function toggle(name: string, v: boolean | 'indeterminate') {
  const s = new Set(selected.value)
  if (v === true) s.add(name)
  else s.delete(name)
  selected.value = s
}
const commitAfter = ref(true)

async function update() {
  const r = repo.value
  if (!r) return
  const all = selected.value.size === selectable.value.length
  await actions.start({ kind: 'update', repo: r.id, inputs: all ? [] : [...selected.value], commit: commitAfter.value && r.git.is_repo }, { open: true })
}

// Message de commit de flake.lock : changements de la dernière mise à jour non commitée.
const lastUpdateChanges = computed<Change[] | null>(() => {
  const j = live.jobs.value.find(x => x.kind === 'update' && x.repo_id === id.value && x.state === 'succeeded')
  const res = j?.result as { changes?: Change[], committed?: boolean } | null | undefined
  return res && !res.committed ? res.changes ?? null : null
})
const commitOpen = ref(false)
const systemOpen = ref(false)

const sync = computed(() => repo.value?.sync ?? null)
const refusal = computed(() => syncRefusal(sync.value))

const roleMenu = computed(() => {
  const r = repo.value
  if (!r) return []
  const items = []
  if (r.role === 'detected' || r.role === 'ignored') items.push({ label: 'Suivre', icon: IconTrack, run: () => void roles.setRole(r, 'tracked') })
  if (r.role === 'tracked') items.push({ label: 'Ne plus suivre', icon: IconUntrack, run: () => void roles.setRole(r, 'detected') })
  if (r.role !== 'system') items.push({ label: 'Définir comme système…', icon: IconSystem, run: () => (systemOpen.value = true) })
  if (r.role !== 'ignored' && r.role !== 'system') items.push({ label: 'Ignorer', icon: IconIgnore, run: () => void roles.setRole(r, 'ignored') })
  return items
})
</script>

<template>
  <div>
    <NuxtLink to="/depots" class="mb-3 inline-flex items-center gap-1.5 text-sm text-muted hover:text-fg">
      <IconBack class="size-3.5" aria-hidden="true" />Dépôts
    </NuxtLink>

    <ErrorNote v-if="res.error.value && !repo" :message="res.error.value" :piste="res.piste.value" :retry="res.refresh" />

    <div v-else-if="!repo" aria-busy="true">
      <div class="skeleton h-6 w-48" />
      <div class="skeleton mt-2 h-4 w-80" />
      <div class="panel mt-6 h-64" />
    </div>

    <template v-else>
      <PageHeader :title="repo.name">
        <template #subtitle>
          <span class="flex flex-wrap items-center gap-2">
            <code :title="repo.path">{{ tildify(repo.path) }}</code>
            <Badge>{{ ROLE_SINGULAR[repo.role] }}</Badge>
            <RepoBadges :repo="liveRepo ?? repo" />
          </span>
        </template>
        <template #actions>
          <button v-if="maintained" type="button" class="btn" :disabled="busy" @click="actions.start({ kind: 'check', repo: repo.id })">
            <IconCheck />Vérifier
          </button>
          <button v-if="repo.role !== 'tracked' && repo.role !== 'system'" type="button" class="btn btn-primary" @click="roles.setRole(repo, 'tracked')">
            <IconTrack />Suivre
          </button>
          <button type="button" class="btn" @click="actions.openTerminal(repo.id)">
            <IconTerminal />Ouvrir un terminal
          </button>
          <ActionsMenu v-if="roleMenu.length" :items="roleMenu" label="Rôle du dépôt" />
        </template>
      </PageHeader>

      <NuxtLink v-if="activeJob" :to="`/jobs/${activeJob.id}`" class="panel mb-4 flex items-center gap-3 px-4 py-3 transition-colors hover:border-line-strong">
        <StatusDot tone="info" pulse />
        <span class="min-w-0 flex-1">
          <span class="block text-sm font-medium">{{ activeJob.label }}</span>
          <span class="block truncate text-xs text-muted">{{ progressLine(activeJob.progress) || 'En cours' }}</span>
        </span>
        <ProgressBar class="hidden max-w-48 sm:block" :percent="activeJob.progress.percent" :label="activeJob.label" />
      </NuxtLink>

      <ErrorNote v-if="repo.error" class="mb-4" :message="`Dernière vérification : ${repo.error}`" />

      <div class="grid grid-cols-[minmax(0,1fr)] items-start gap-4 xl:grid-cols-[minmax(0,1fr)_320px]">
        <!-- Inputs -->
        <section class="panel min-w-0" aria-labelledby="inputs-titre">
          <div class="panel-head">
            <h2 id="inputs-titre" class="panel-title flex-1">
              Inputs
            </h2>
            <span class="text-xs text-muted">
              <template v-if="repo.checked_at">vérifié {{ relativeTime(repo.checked_at, live.now.value) }}</template>
              <template v-else-if="maintained">pas encore vérifié</template>
            </span>
          </div>
          <ErrorNote v-if="repo.inputs_error" class="m-3" compact :message="repo.inputs_error" />
          <div v-else-if="!rows.length" class="px-4 py-6 text-center text-sm text-muted">
            Ce dépôt flake n'a aucun input.
          </div>
          <div v-else class="overflow-x-auto">
            <table class="table">
              <thead>
                <tr>
                  <th v-if="maintained" class="w-9 !pr-0">
                    <UiCheckbox :model-value="allState" aria-label="Tout sélectionner" @update:model-value="toggleAll" />
                  </th>
                  <th>Input</th>
                  <th class="hidden md:table-cell">
                    Type
                  </th>
                  <th>Actuelle</th>
                  <th>Nouvelle</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="r in rows" :key="r.name">
                  <td v-if="maintained" class="!pr-0">
                    <UiCheckbox v-if="!r.input?.follows" :model-value="selected.has(r.name)" :aria-label="`Sélectionner ${r.name}`" @update:model-value="v => toggle(r.name, v)" />
                  </td>
                  <td class="max-w-[220px]">
                    <div class="truncate font-medium">
                      {{ r.name }}
                    </div>
                    <div v-if="r.input?.url" class="mono hidden truncate text-xs text-subtle sm:block" :title="r.input.url">
                      {{ r.input.url }}
                    </div>
                  </td>
                  <td class="hidden text-muted md:table-cell">
                    {{ r.input?.follows ? 'suit un autre input' : (r.input?.kind ?? '—') }}
                  </td>
                  <td class="whitespace-nowrap">
                    <code class="text-xs">{{ r.input?.short_rev ?? shortRev(r.input?.rev) }}</code>
                    <span v-if="r.input?.last_modified" class="ml-2 hidden text-xs text-muted sm:inline" :title="formatFull(r.input.last_modified)">{{ formatDate(r.input.last_modified) }}</span>
                  </td>
                  <td class="whitespace-nowrap">
                    <template v-if="r.change">
                      <Badge v-if="r.change.old_rev === null" tone="ok">ajouté</Badge>
                      <Badge v-else-if="r.change.new_rev === null" tone="error">retiré</Badge>
                      <template v-else>
                        <code class="text-xs font-medium text-warn-text">{{ shortRev(r.change.new_rev) }}</code>
                        <span v-if="r.change.new_date" class="ml-2 hidden text-xs text-muted sm:inline" :title="formatFull(r.change.new_date)">{{ formatDate(r.change.new_date) }}</span>
                      </template>
                    </template>
                    <span v-else-if="r.input?.follows" class="text-xs text-subtle">—</span>
                    <span v-else-if="repo.updates" class="text-xs text-ok-text">à jour</span>
                    <span v-else class="text-xs text-subtle">non vérifié</span>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
          <div v-if="maintained && rows.length" class="flex flex-wrap items-center gap-3 border-t border-line px-4 py-3">
            <span class="tnum text-sm text-muted">{{ selected.size ? plural(selected.size, 'input sélectionné', 'inputs sélectionnés') : 'Aucun input sélectionné' }}</span>
            <UiCheckbox v-if="repo.git.is_repo" v-model="commitAfter" label="Commiter flake.lock ensuite" class="sm:ml-auto" />
            <button type="button" class="btn btn-primary" :class="repo.git.is_repo ? '' : 'sm:ml-auto'" :disabled="busy || !selected.size" @click="update">
              <IconUpdate />{{ selected.size === selectable.length ? 'Mettre à jour tout' : 'Mettre à jour la sélection' }}
            </button>
          </div>
          <p v-else-if="!maintained" class="flex items-center gap-2 border-t border-line px-4 py-3 text-sm text-muted">
            <IconInfo class="size-4 shrink-0" aria-hidden="true" />Suivez ce dépôt pour le vérifier et le mettre à jour.
          </p>
        </section>

        <div class="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4">
          <!-- Git -->
          <section class="panel" aria-labelledby="git-titre">
            <div class="panel-head">
              <h2 id="git-titre" class="panel-title flex-1">
                Git
              </h2>
              <span v-if="repo.git.is_repo" class="flex min-w-0 items-center gap-1.5 text-xs text-muted">
                <IconBranch class="size-3.5 shrink-0" aria-hidden="true" /><span class="mono truncate">{{ repo.git.branch ?? 'HEAD détachée' }}</span>
              </span>
            </div>
            <p v-if="!repo.git.is_repo" class="px-4 py-3 text-sm text-muted">
              Ce dépôt flake n'est pas sous git : pas de commit ni de synchronisation.
            </p>
            <template v-else>
              <div class="px-4 py-3 text-sm">
                <p v-if="!repo.git.dirty.length && !repo.git.lock_dirty" class="text-muted">
                  Arbre propre, rien à commiter.
                </p>
                <template v-else>
                  <p v-if="repo.git.lock_dirty" class="mb-2 flex items-center gap-2">
                    <Badge tone="warn">flake.lock modifié</Badge>
                  </p>
                  <details v-if="repo.git.dirty.length" class="group" :open="repo.git.dirty.length <= 5">
                    <summary class="cursor-pointer text-muted hover:text-fg">
                      {{ plural(repo.git.dirty.length, 'autre fichier modifié', 'autres fichiers modifiés') }}
                    </summary>
                    <ul class="mono mt-2 max-h-40 overflow-y-auto rounded-md bg-log px-3 py-2 text-xs leading-5">
                      <li v-for="f in repo.git.dirty" :key="f" class="truncate" :title="f">
                        {{ f }}
                      </li>
                    </ul>
                  </details>
                </template>
              </div>
              <div class="flex flex-wrap gap-2 border-t border-line px-4 py-3">
                <button type="button" class="btn btn-sm" :disabled="busy || (!repo.git.dirty.length && !repo.git.lock_dirty)" @click="commitOpen = true">
                  <IconCommit />Commit…
                </button>
                <button type="button" class="btn btn-sm" :disabled="busy || !sync?.upstream || !sync?.ahead" @click="actions.start({ kind: 'push', repo: repo.id })">
                  <IconPush />Envoyer<span v-if="sync?.ahead" class="tnum text-subtle">{{ sync.ahead }}</span>
                </button>
              </div>
            </template>
          </section>

          <!-- Synchronisation -->
          <section v-if="repo.git.is_repo" class="panel" aria-labelledby="sync-titre">
            <div class="panel-head">
              <h2 id="sync-titre" class="panel-title flex-1">
                Synchronisation
              </h2>
            </div>
            <ErrorNote v-if="repo.sync_error" class="m-3" compact :message="repo.sync_error" />
            <div v-else-if="sync" class="grid gap-2 px-4 py-3 text-sm">
              <div class="flex items-center justify-between gap-3">
                <span class="text-muted">Amont</span>
                <code class="truncate text-xs">{{ sync.upstream ?? 'aucun' }}</code>
              </div>
              <div class="grid grid-cols-2 gap-2">
                <div class="rounded-md bg-surface-2 px-3 py-2">
                  <div class="text-xs text-muted">
                    En retard
                  </div>
                  <div class="tnum text-lg font-semibold" :class="sync.behind ? 'text-warn-text' : ''">
                    {{ sync.behind }}
                  </div>
                </div>
                <div class="rounded-md bg-surface-2 px-3 py-2">
                  <div class="text-xs text-muted">
                    En avance
                  </div>
                  <div class="tnum text-lg font-semibold">
                    {{ sync.ahead }}
                  </div>
                </div>
              </div>
              <p class="text-xs text-subtle">
                D'après le dernier fetch : {{ sync.summary }}.
              </p>
              <p v-if="refusal && sync.behind" class="rounded-md bg-warn-soft px-3 py-2 text-xs text-warn-text">
                Synchronisation refusée : {{ refusal }}
              </p>
            </div>
            <div class="flex flex-wrap gap-2 border-t border-line px-4 py-3">
              <button type="button" class="btn btn-sm" :disabled="busy || !sync?.upstream" @click="actions.start({ kind: 'fetch', repo: repo.id })">
                <IconFetch />Récupérer
              </button>
              <UiTip :text="refusal ?? 'git fetch puis pull --ff-only'">
                <span>
                  <button type="button" class="btn btn-sm" :disabled="busy || !!refusal" @click="actions.start({ kind: 'sync', repo: repo.id })">
                    <IconSync />Synchroniser
                  </button>
                </span>
              </UiTip>
            </div>
          </section>
        </div>
      </div>

      <CommitDialog v-model:open="commitOpen" :repo="repo" :lock-changes="lastUpdateChanges" />
      <SetSystemDialog v-model:open="systemOpen" :repo="repo" />
    </template>
  </div>
</template>
