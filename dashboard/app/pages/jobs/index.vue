<script setup lang="ts">
import IconJobs from '~icons/lucide/activity'
import { isActive } from '~/utils/labels'

useHead({ title: 'Jobs · Gestion des flakes' })
const live = useLive()

type Filter = 'all' | 'active' | 'failed'
const filter = ref<Filter>('all')
const FILTERS: { value: Filter, label: string }[] = [
  { value: 'all', label: 'Tous' },
  { value: 'active', label: 'En cours' },
  { value: 'failed', label: 'Échecs' },
]
const list = computed(() => live.jobs.value.filter((j) => {
  if (filter.value === 'active') return isActive(j.state)
  if (filter.value === 'failed') return j.state === 'failed' || j.state === 'rolled_back'
  return true
}))
const count = (f: Filter) => live.jobs.value.filter(j => f === 'all' || (f === 'active' ? isActive(j.state) : j.state === 'failed' || j.state === 'rolled_back')).length
</script>

<template>
  <div>
    <PageHeader title="Jobs" subtitle="Opérations longues exécutées par le démon, lancées d'ici, de la CLI ou de l'icône d'état." />
    <div class="mb-3 inline-flex rounded-lg border border-line bg-surface-2 p-0.5" role="radiogroup" aria-label="Filtre">
      <button
        v-for="f in FILTERS"
        :key="f.value"
        type="button"
        role="radio"
        :aria-checked="filter === f.value"
        class="flex h-7 items-center gap-1.5 rounded-md px-3 text-sm transition-colors"
        :class="filter === f.value ? 'bg-surface font-medium text-fg shadow-card' : 'text-muted hover:text-fg'"
        @click="filter = f.value"
      >
        {{ f.label }} <span class="tnum text-xs text-subtle">{{ count(f.value) }}</span>
      </button>
    </div>
    <div v-if="live.state.connection === 'connecting' && !list.length" class="panel divide-y divide-line" aria-busy="true">
      <div v-for="i in 4" :key="i" class="flex items-center gap-3 px-4 py-3">
        <div class="skeleton size-2 rounded-full" /><div class="skeleton h-4 w-48" />
      </div>
    </div>
    <div v-else-if="list.length" class="panel divide-y divide-line">
      <JobRow v-for="j in list" :key="j.id" :job="j" show-repo />
    </div>
    <div v-else class="panel">
      <EmptyState
        :title="filter === 'all' ? 'Aucun job depuis le démarrage du démon' : filter === 'active' ? 'Aucun job en cours' : 'Aucun échec'"
        body="Vérifier, mettre à jour, appliquer ou nettoyer crée un job : il apparaît ici avec sa progression et son journal."
      >
        <template #icon>
          <IconJobs />
        </template>
      </EmptyState>
    </div>
  </div>
</template>
