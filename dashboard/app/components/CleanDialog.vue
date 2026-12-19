<script setup lang="ts">
import { RadioGroupIndicator, RadioGroupItem, RadioGroupRoot } from 'reka-ui'
import type { Generation } from '~/utils/types'

const props = defineProps<{ generations: Generation[] }>()
const open = defineModel<boolean>('open', { required: true })
const actions = useActions()
const live = useLive()
const mode = ref<'keep' | 'older'>('keep')
const keep = ref(5)
const days = ref(30)
const busy = ref(false)

const valid = computed(() => (mode.value === 'keep' ? Number.isInteger(keep.value) && keep.value >= 1 && keep.value <= 100 : Number.isInteger(days.value) && days.value >= 1 && days.value <= 3650))
const policy = computed(() => (mode.value === 'keep' ? { keep: keep.value } : { older_than_days: days.value }))
const doomed = computed(() => (valid.value ? deletable(props.generations, policy.value, live.now.value) : []))
const doomedSet = computed(() => new Set(doomed.value))
const sorted = computed(() => [...props.generations].sort((a, b) => b.number - a.number))

async function submit() {
  if (!valid.value || !doomed.value.length) return
  busy.value = true
  const job = await actions.start({ kind: 'clean', ...policy.value }, { open: true })
  busy.value = false
  if (job) open.value = false
}
</script>

<template>
  <UiDialog v-model:open="open" title="Nettoyage" description="Supprime d'anciennes générations puis le contenu du store devenu inutile. La génération active et celle du démarrage sont toujours gardées." width="560px">
    <RadioGroupRoot v-model="mode" class="grid gap-2" aria-label="Règle de nettoyage">
      <div class="flex flex-wrap items-center gap-3 rounded-lg border border-line px-3 py-2.5" :class="mode === 'keep' ? 'border-accent bg-accent-soft' : ''">
        <RadioGroupItem id="clean-keep" value="keep" class="flex size-4 shrink-0 items-center justify-center rounded-full border border-line-strong bg-surface data-[state=checked]:border-accent">
          <RadioGroupIndicator class="size-2 rounded-full bg-accent" />
        </RadioGroupItem>
        <label for="clean-keep" class="flex-1 text-sm font-medium">Garder les plus récentes</label>
        <input v-model.number="keep" type="number" min="1" max="100" class="field tnum w-20" aria-label="Nombre de générations gardées" :disabled="mode !== 'keep'" @focus="mode = 'keep'">
      </div>
      <div class="flex flex-wrap items-center gap-3 rounded-lg border border-line px-3 py-2.5" :class="mode === 'older' ? 'border-accent bg-accent-soft' : ''">
        <RadioGroupItem id="clean-older" value="older" class="flex size-4 shrink-0 items-center justify-center rounded-full border border-line-strong bg-surface data-[state=checked]:border-accent">
          <RadioGroupIndicator class="size-2 rounded-full bg-accent" />
        </RadioGroupItem>
        <label for="clean-older" class="flex-1 text-sm font-medium">Supprimer celles de plus de</label>
        <span class="flex items-center gap-2">
          <input v-model.number="days" type="number" min="1" max="3650" class="field tnum w-20" aria-label="Âge en jours" :disabled="mode !== 'older'">
          <span class="text-sm text-muted">jours</span>
        </span>
      </div>
    </RadioGroupRoot>

    <div class="mt-4">
      <div class="mb-1.5 flex items-center justify-between text-xs">
        <span class="font-medium text-muted">Aperçu</span>
        <span class="tnum" :class="doomed.length ? 'text-err-text' : 'text-muted'">{{ doomed.length ? plural(doomed.length, 'génération supprimée', 'générations supprimées') : 'Rien à supprimer' }}</span>
      </div>
      <ul class="max-h-56 divide-y divide-line overflow-y-auto rounded-lg border border-line text-sm">
        <li v-for="g in sorted" :key="g.number" class="flex items-center gap-3 px-3 py-1.5" :class="doomedSet.has(g.number) ? 'bg-err-soft/60' : ''">
          <span class="tnum w-10 font-medium" :class="doomedSet.has(g.number) ? 'text-err-text line-through' : ''">{{ g.number }}</span>
          <span class="flex-1 text-muted">{{ formatDateTime(g.date) }}</span>
          <Badge v-if="g.current" tone="ok">Active</Badge>
          <Badge v-if="g.booted" tone="info">Démarrage</Badge>
          <span v-if="doomedSet.has(g.number)" class="text-xs text-err-text">supprimée</span>
          <span v-else-if="!g.current && !g.booted" class="text-xs text-subtle">gardée</span>
        </li>
      </ul>
    </div>
    <template #footer>
      <button type="button" class="btn" @click="open = false">
        Annuler
      </button>
      <button type="button" class="btn btn-danger" :disabled="busy || !valid || !doomed.length || actions.privilegedBusy.value" @click="submit">
        Supprimer {{ doomed.length ? plural(doomed.length, 'génération', 'générations') : '' }}
      </button>
    </template>
  </UiDialog>
</template>
