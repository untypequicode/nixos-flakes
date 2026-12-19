<script setup lang="ts">
import { api } from '~/utils/api'
import type { ClosureChange, Generation } from '~/utils/types'
import IconCompare from '~icons/lucide/git-compare'
import IconRollback from '~icons/lucide/undo-2'
import IconClean from '~icons/lucide/brush-cleaning'
import IconSwitch from '~icons/lucide/circle-play'
import IconX from '~icons/lucide/x'

useHead({ title: 'Générations · Gestion des flakes' })

const live = useLive()
const actions = useActions()
const d = useDialogs()
const route = useRoute()
const router = useRouter()

const res = useResource(
  async signal => (await api.get<{ generations: Generation[] }>('/api/generations', signal)).generations,
  [() => live.state.generationsVersion],
)
const gens = computed(() => res.data.value ?? [])

// Comparaison : deux générations cochées (la plus ancienne → la plus récente).
const picked = ref<number[]>([])
function pick(n: number, v: boolean | 'indeterminate') {
  const s = picked.value.filter(x => x !== n)
  if (v === true) s.push(n)
  picked.value = s.slice(-2)
}
const pair = computed(() => (picked.value.length === 2 ? [Math.min(...picked.value), Math.max(...picked.value)] as const : null))
const diff = ref<{ from: number, to: number, changes: ClosureChange[] } | null>(null)
const diffLoading = ref(false)
const diffError = ref<string | null>(null)
const kindFilter = ref<'all' | 'changed' | 'added' | 'removed'>('all')

async function compare(from?: number, to?: number) {
  const a = from ?? pair.value?.[0]
  const b = to ?? pair.value?.[1]
  if (!a || !b) return
  diffLoading.value = true
  diffError.value = null
  diff.value = null
  kindFilter.value = 'all'
  try {
    diff.value = await api.get(`/api/generations/diff?from=${a}&to=${b}`)
    await nextTick()
    document.getElementById('diff-titre')?.scrollIntoView({ block: 'start', behavior: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' })
  }
  catch (e) {
    diffError.value = errorText(e)
  }
  finally {
    diffLoading.value = false
  }
}
const shownChanges = computed(() => {
  const c = diff.value?.changes ?? []
  if (kindFilter.value === 'all') return c
  if (kindFilter.value === 'changed') return c.filter(x => x.kind === 'changed' || x.kind === 'size')
  return c.filter(x => x.kind === kindFilter.value)
})
function compareWithCurrent(g: Generation) {
  const cur = gens.value.find(x => x.current)
  if (!cur || cur.number === g.number) return
  picked.value = [g.number, cur.number]
  void compare(Math.min(g.number, cur.number), Math.max(g.number, cur.number))
}

// Changement de génération.
const switchTarget = ref<Generation | null>(null)
const switchOpen = ref(false)
const switching = ref(false)
async function doSwitch() {
  if (!switchTarget.value) return
  switching.value = true
  const job = await actions.start({ kind: 'switch_to', generation: switchTarget.value.number }, { open: true })
  switching.value = false
  if (job) switchOpen.value = false
}

const cleanOpen = ref(false)
onMounted(() => {
  if (route.query.nettoyage) {
    cleanOpen.value = true
    void router.replace({ query: {} })
  }
})

function rowMenu(g: Generation) {
  return [
    { label: 'Passer à cette génération…', icon: IconSwitch, disabled: g.current || actions.privilegedBusy.value, run: () => { switchTarget.value = g; switchOpen.value = true } },
    { label: 'Comparer avec l\'active', icon: IconCompare, disabled: g.current, run: () => compareWithCurrent(g) },
  ]
}
</script>

<template>
  <div>
    <PageHeader title="Générations" subtitle="États du système produits par chaque application.">
      <template #actions>
        <button type="button" class="btn" :disabled="!pair || diffLoading" @click="compare()">
          <IconCompare />Comparer<span v-if="pair" class="tnum text-subtle">{{ pair[0] }} → {{ pair[1] }}</span>
        </button>
        <button type="button" class="btn" :disabled="actions.privilegedBusy.value" @click="d.rollback = true">
          <IconRollback />Revenir à la précédente
        </button>
        <button type="button" class="btn" :disabled="!gens.length || actions.privilegedBusy.value" @click="cleanOpen = true">
          <IconClean />Nettoyage…
        </button>
      </template>
    </PageHeader>

    <ErrorNote v-if="res.error.value && !res.data.value" :message="res.error.value" :piste="res.piste.value" :retry="res.refresh" />
    <div v-else-if="!res.data.value" class="panel divide-y divide-line" aria-busy="true">
      <div v-for="i in 6" :key="i" class="flex gap-6 px-4 py-3">
        <div class="skeleton h-4 w-8" /><div class="skeleton h-4 w-32" /><div class="skeleton h-4 w-40" />
      </div>
    </div>

    <template v-else>
      <div class="panel overflow-hidden">
        <div class="overflow-x-auto">
          <table class="table">
            <thead>
              <tr>
                <th class="w-9 !pr-0">
                  <span class="sr-only">Comparer</span>
                </th>
                <th class="w-16">
                  N°
                </th>
                <th>Date</th>
                <th class="hidden sm:table-cell">
                  NixOS
                </th>
                <th class="hidden md:table-cell">
                  Noyau
                </th>
                <th />
                <th class="w-10">
                  <span class="sr-only">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="g in gens" :key="g.number" :class="g.current ? 'bg-ok-soft/40' : ''">
                <td class="!pr-0">
                  <UiCheckbox :model-value="picked.includes(g.number)" :aria-label="`Comparer la génération ${g.number}`" @update:model-value="v => pick(g.number, v)" />
                </td>
                <td class="tnum font-semibold">
                  {{ g.number }}
                </td>
                <td class="whitespace-nowrap">
                  <span :title="formatFull(g.date)">{{ formatDateTime(g.date) }}</span>
                  <span class="ml-2 hidden text-xs text-subtle lg:inline">{{ relativeTime(g.date, live.now.value) }}</span>
                </td>
                <td class="mono hidden max-w-[260px] truncate text-xs sm:table-cell" :title="g.nixos_version ?? undefined">
                  {{ g.nixos_version ?? '—' }}
                </td>
                <td class="mono hidden text-xs text-muted md:table-cell">
                  {{ g.kernel_version ?? '—' }}
                </td>
                <td>
                  <span class="flex gap-1.5">
                    <Badge v-if="g.current" tone="ok">Active</Badge>
                    <Badge v-if="g.booted" tone="info">Démarrage</Badge>
                  </span>
                </td>
                <td class="!py-1">
                  <ActionsMenu ghost :items="rowMenu(g)" :label="`Actions pour la génération ${g.number}`" />
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p v-if="!gens.length" class="px-4 py-6 text-center text-sm text-muted">
          Aucune génération trouvée dans /nix/var/nix/profiles.
        </p>
      </div>
      <p class="mt-2 px-1 text-xs text-subtle">
        Cochez deux générations pour les comparer.
      </p>

      <!-- Comparaison -->
      <section v-if="diffLoading || diff || diffError" class="panel mt-5" aria-labelledby="diff-titre">
        <div class="panel-head flex-wrap py-2">
          <h2 id="diff-titre" class="panel-title flex-1">
            <template v-if="diff">
              Génération {{ diff.from }} → {{ diff.to }}
            </template>
            <template v-else>
              Comparaison
            </template>
          </h2>
          <template v-if="diff?.changes.length">
            <span class="tnum text-xs text-muted">{{ plural(diff.changes.length, 'paquet', 'paquets') }} · <span :class="totalDelta(diff.changes) > 0 ? 'text-warn-text' : 'text-ok-text'">{{ formatDelta(totalDelta(diff.changes)) }}</span></span>
            <select v-model="kindFilter" class="field h-7 w-auto py-0 text-xs" aria-label="Filtrer les changements">
              <option value="all">
                Tous
              </option>
              <option value="changed">
                Modifiés
              </option>
              <option value="added">
                Ajoutés
              </option>
              <option value="removed">
                Retirés
              </option>
            </select>
          </template>
          <button type="button" class="btn btn-ghost btn-sm btn-icon" aria-label="Fermer la comparaison" @click="diff = null; diffError = null">
            <IconX />
          </button>
        </div>
        <div v-if="diffLoading" class="grid gap-2 p-4">
          <div v-for="i in 5" :key="i" class="skeleton h-4" />
        </div>
        <ErrorNote v-else-if="diffError" class="m-3" compact :message="diffError" />
        <p v-else-if="diff && !diff.changes.length" class="px-4 py-6 text-center text-sm text-muted">
          Aucune différence de clôture entre ces deux générations.
        </p>
        <div v-else-if="diff" class="max-h-[60vh] overflow-auto">
          <table class="table">
            <thead>
              <tr>
                <th>Paquet</th>
                <th>Versions</th>
                <th class="text-right">
                  Taille
                </th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="c in shownChanges" :key="c.name">
                <td class="font-medium">
                  <span class="flex items-center gap-2">
                    {{ c.name }}
                    <Badge v-if="c.kind === 'added'" tone="ok">ajouté</Badge>
                    <Badge v-else-if="c.kind === 'removed'" tone="error">retiré</Badge>
                  </span>
                </td>
                <td class="mono text-xs">
                  <template v-if="c.kind === 'size'">
                    <span class="text-subtle">{{ versions(c.new_versions) }}</span>
                  </template>
                  <template v-else>
                    <span class="text-muted">{{ versions(c.old_versions) }}</span>
                    <span class="px-1.5 text-subtle">→</span>
                    <span>{{ versions(c.new_versions) }}</span>
                  </template>
                </td>
                <td class="tnum whitespace-nowrap text-right text-xs" :class="(c.size_delta_bytes ?? 0) > 0 ? 'text-warn-text' : (c.size_delta_bytes ?? 0) < 0 ? 'text-ok-text' : 'text-subtle'">
                  {{ formatDelta(c.size_delta_bytes) || '—' }}
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </template>

    <UiDialog v-model:open="switchOpen" :title="`Passer à la génération ${switchTarget?.number ?? ''}`">
      <p v-if="switchTarget" class="text-sm">
        La génération <strong class="tnum">{{ switchTarget.number }}</strong> du {{ formatDateTime(switchTarget.date) }}<span v-if="switchTarget.nixos_version"> (NixOS {{ switchTarget.nixos_version }})</span> sera activée tout de suite et au démarrage.
      </p>
      <p class="mt-3 text-sm text-muted">
        Les droits système seront demandés. L'opération ne peut pas être annulée une fois lancée.
      </p>
      <template #footer>
        <button type="button" class="btn" @click="switchOpen = false">
          Annuler
        </button>
        <button type="button" class="btn btn-primary" :disabled="switching || actions.privilegedBusy.value" @click="doSwitch">
          Passer à cette génération
        </button>
      </template>
    </UiDialog>
    <CleanDialog v-model:open="cleanOpen" :generations="gens" />
  </div>
</template>
