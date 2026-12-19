<script setup lang="ts">
import { RadioGroupIndicator, RadioGroupItem, RadioGroupRoot } from 'reka-ui'
import type { ApplyMode } from '~/utils/types'
import IconShield from '~icons/lucide/shield-check'

const open = defineModel<boolean>('open', { required: true })
const live = useLive()
const actions = useActions()
const mode = ref<ApplyMode>('switch')
const busy = ref(false)

const MODES: { value: ApplyMode, title: string, body: string }[] = [
  { value: 'switch', title: 'Maintenant et au démarrage', body: 'Active la nouvelle configuration tout de suite et l\'inscrit comme génération de démarrage (switch).' },
  { value: 'boot', title: 'Au prochain démarrage', body: 'Inscrit la génération sans rien changer à la session en cours (boot).' },
  { value: 'test', title: 'Maintenant, à l\'essai', body: 'Active sans l\'inscrire au démarrage : un redémarrage revient à l\'état actuel (test).' },
]

const target = computed(() => live.state.status?.helper_target ?? null)
const differs = computed(() => {
  const s = live.state.status?.system_repo?.path
  return target.value && s && target.value.repo !== s
})

watch(open, (o) => {
  if (o) mode.value = 'switch'
})

async function submit() {
  busy.value = true
  const job = await actions.start({ kind: 'apply', mode: mode.value }, { open: true })
  busy.value = false
  if (job) open.value = false
}
</script>

<template>
  <UiDialog v-model:open="open" title="Appliquer la configuration" description="Construit le dépôt système puis active la configuration sur la machine.">
    <RadioGroupRoot v-model="mode" class="grid gap-2" aria-label="Mode d'application">
      <RadioGroupItem
        v-for="m in MODES"
        :key="m.value"
        :value="m.value"
        class="group flex items-start gap-3 rounded-lg border border-line px-3 py-2.5 text-left transition-colors hover:bg-surface-2 data-[state=checked]:border-accent data-[state=checked]:bg-accent-soft"
      >
        <span class="mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-line-strong bg-surface group-data-[state=checked]:border-accent">
          <RadioGroupIndicator class="size-2 rounded-full bg-accent" />
        </span>
        <span class="min-w-0">
          <span class="flex items-center gap-2 text-sm font-medium">
            {{ m.title }}
            <code class="text-2xs text-subtle">{{ m.value }}</code>
          </span>
          <span class="mt-0.5 block text-sm text-muted">{{ m.body }}</span>
        </span>
      </RadioGroupItem>
    </RadioGroupRoot>
    <dl v-if="target" class="mt-4 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
      <dt class="text-muted">
        Dépôt
      </dt>
      <dd class="mono truncate" :title="target.repo">
        {{ tildify(target.repo) }}
      </dd>
      <dt class="text-muted">
        Configuration
      </dt>
      <dd class="mono">
        {{ target.attr }}
      </dd>
    </dl>
    <p v-if="differs" class="mt-3 rounded-md bg-warn-soft px-3 py-2 text-sm text-warn-text">
      L'assistant privilégié applique {{ target?.repo }}, différent du dépôt système choisi ici : il ne lit que la configuration NixOS (flakePath).
    </p>
    <p v-if="live.state.status?.helper_target_error" class="mt-3">
      <ErrorNote compact :message="live.state.status.helper_target_error" />
    </p>
    <p class="mt-4 flex items-center gap-2 text-xs text-muted">
      <IconShield class="size-3.5" aria-hidden="true" />
      Les droits système seront demandés.
    </p>
    <template #footer>
      <button type="button" class="btn" @click="open = false">
        Annuler
      </button>
      <button type="button" class="btn btn-primary" :disabled="busy || actions.privilegedBusy.value" @click="submit">
        Appliquer
      </button>
    </template>
  </UiDialog>
</template>
