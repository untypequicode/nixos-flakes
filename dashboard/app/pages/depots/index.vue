<script setup lang="ts">
import { api } from '~/utils/api'
import type { Repo, Role } from '~/utils/types'
import { ROLE_LABEL } from '~/utils/labels'
import IconScan from '~icons/lucide/scan-search'
import IconCheck from '~icons/lucide/refresh-cw'
import IconTrack from '~icons/lucide/bookmark-plus'
import IconUntrack from '~icons/lucide/bookmark-minus'
import IconIgnore from '~icons/lucide/eye-off'
import IconSystem from '~icons/lucide/monitor-cog'
import IconTerminal from '~icons/lucide/terminal'
import IconRepos from '~icons/lucide/folder-git-2'
import IconFilter from '~icons/lucide/list-filter'

useHead({ title: 'Dépôts · Gestion des flakes' })

const live = useLive()
const actions = useActions()
const roles = useRepoRoles()
const toasts = useToasts()
const route = useRoute()
const router = useRouter()

const filter = ref('')
const scanning = ref(false)
const showIgnored = ref(false)
const systemTarget = ref<Repo | null>(null)
const systemOpen = ref(false)

const ORDER: Role[] = ['system', 'tracked', 'detected', 'ignored']
const groups = computed(() => {
  const q = filter.value.trim().toLowerCase()
  const list = (live.state.repos ?? []).filter(r => !q || r.name.toLowerCase().includes(q) || r.path.toLowerCase().includes(q))
  return ORDER.map(role => ({ role, repos: list.filter(r => r.role === role) }))
})

async function scan() {
  scanning.value = true
  try {
    const r = await api.post<{ repos: Repo[] }>('/api/scan', {})
    live.state.repos = r.repos
    const n = r.repos.filter(x => x.role === 'detected').length
    toasts.push({ tone: 'ok', title: 'Scan terminé', body: `${plural(n, 'dépôt détecté', 'dépôts détectés')} non suivis.` })
  }
  catch (e) {
    toasts.error('Scan impossible', e)
  }
  finally {
    scanning.value = false
  }
}

onMounted(() => {
  if (route.query.scan) {
    void router.replace({ query: {} })
    void scan()
  }
})

function menu(r: Repo) {
  const items = []
  if (r.role === 'system' || r.role === 'tracked') {
    items.push({ label: 'Vérifier', icon: IconCheck, disabled: !!r.job, run: () => void actions.start({ kind: 'check', repo: r.id }) })
  }
  if (r.role === 'detected' || r.role === 'ignored') items.push({ label: 'Suivre', icon: IconTrack, run: () => void roles.setRole(r, 'tracked') })
  if (r.role === 'tracked') items.push({ label: 'Ne plus suivre', icon: IconUntrack, run: () => void roles.setRole(r, 'detected') })
  if (r.role !== 'system') {
    items.push({ label: 'Définir comme système…', icon: IconSystem, run: () => { systemTarget.value = r; systemOpen.value = true } })
  }
  if (r.role !== 'ignored' && r.role !== 'system') items.push({ label: 'Ignorer', icon: IconIgnore, run: () => void roles.setRole(r, 'ignored') })
  items.push({ label: 'Ouvrir un terminal', icon: IconTerminal, separator: true, run: () => void actions.openTerminal(r.id) })
  return items
}

const EMPTY: Record<Role, string> = {
  system: 'Aucun dépôt système : choisissez-en un parmi les dépôts détectés.',
  tracked: 'Aucun dépôt suivi. Suivez un dépôt détecté pour le vérifier et le mettre à jour.',
  detected: 'Aucun autre dépôt flake trouvé sous les racines de scan.',
  ignored: 'Aucun dépôt ignoré.',
}
</script>

<template>
  <div>
    <PageHeader title="Dépôts" subtitle="Dépôts flake de la machine : seuls le dépôt système et les dépôts suivis sont vérifiés et mis à jour.">
      <template #actions>
        <button type="button" class="btn" :disabled="actions.checkingAll.value" @click="actions.start({ kind: 'check' })">
          <IconCheck :class="actions.checkingAll.value ? 'spin' : ''" />Vérifier tout
        </button>
        <button type="button" class="btn" :disabled="scanning" @click="scan">
          <IconScan :class="scanning ? 'motion-safe:animate-pulse' : ''" />{{ scanning ? 'Scan…' : 'Scanner' }}
        </button>
      </template>
    </PageHeader>

    <div class="mb-4 flex items-center gap-2">
      <div class="relative w-full max-w-xs">
        <IconFilter class="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-subtle" aria-hidden="true" />
        <input v-model="filter" type="search" class="field pl-8" placeholder="Filtrer par nom ou chemin" aria-label="Filtrer les dépôts">
      </div>
    </div>

    <ErrorNote v-if="live.state.reposError && !live.state.repos" :message="live.state.reposError" :retry="live.fetchRepos" />

    <div v-else-if="!live.state.repos" class="panel divide-y divide-line" aria-busy="true">
      <div v-for="i in 5" :key="i" class="flex items-center gap-3 px-4 py-3">
        <div class="skeleton h-4 w-40" />
        <div class="skeleton h-3 w-64" />
      </div>
    </div>

    <div v-else class="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-5">
      <template v-for="g in groups" :key="g.role">
        <section v-if="g.role !== 'ignored' || showIgnored || filter" :aria-labelledby="`grp-${g.role}`">
          <h2 :id="`grp-${g.role}`" class="mb-2 flex items-center gap-2 px-1 text-xs font-medium text-muted">
            {{ ROLE_LABEL[g.role] }}
            <span class="tnum text-subtle">{{ g.repos.length }}</span>
          </h2>
          <div v-if="g.repos.length" class="panel divide-y divide-line">
            <div v-for="r in g.repos" :key="r.id" class="group flex items-center gap-3 px-4 py-2.5 transition-colors hover:bg-surface-2">
              <NuxtLink :to="`/depots/${r.id}`" class="flex min-w-0 flex-1 flex-col gap-0.5 sm:flex-row sm:items-center sm:gap-3">
                <span class="min-w-0 sm:w-56 sm:shrink-0">
                  <span class="block truncate text-sm font-medium">{{ r.name }}</span>
                </span>
                <span class="mono min-w-0 flex-1 truncate text-xs text-muted" :title="r.path">{{ tildify(r.path) }}</span>
                <RepoBadges :repo="r" class="sm:justify-end" />
              </NuxtLink>
              <span v-if="r.checked_at" class="hidden w-24 shrink-0 text-right text-xs text-subtle md:block" :title="formatFull(r.checked_at)">{{ relativeTime(r.checked_at, live.now.value) }}</span>
              <ActionsMenu ghost :items="menu(r)" :label="`Actions pour ${r.name}`" />
            </div>
          </div>
          <p v-else class="rounded-lg border border-dashed border-line px-4 py-3 text-sm text-muted">
            {{ filter ? 'Aucun dépôt ne correspond au filtre.' : EMPTY[g.role] }}
          </p>
        </section>
      </template>
      <button v-if="!filter" type="button" class="btn btn-ghost btn-sm justify-self-start" @click="showIgnored = !showIgnored">
        {{ showIgnored ? 'Masquer les dépôts ignorés' : `Afficher les dépôts ignorés (${groups[3]?.repos.length ?? 0})` }}
      </button>
      <EmptyState v-if="!live.state.repos.length" title="Aucun dépôt flake" body="Ajoutez des racines de scan dans les réglages puis lancez un scan.">
        <template #icon>
          <IconRepos />
        </template>
        <NuxtLink to="/reglages" class="btn">
          Ouvrir les réglages
        </NuxtLink>
      </EmptyState>
    </div>

    <SetSystemDialog v-model:open="systemOpen" :repo="systemTarget" />
  </div>
</template>
