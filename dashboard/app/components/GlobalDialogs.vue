<script setup lang="ts">
import { api } from '~/utils/api'
import type { Generation } from '~/utils/types'

const d = useDialogs()
const live = useLive()
const actions = useActions()
const busy = ref(false)

// Mise à jour du dépôt système (tous les inputs).
const commit = ref(true)
const sys = computed(() => live.systemRepo.value)
const pending = computed(() => sys.value?.updates ?? null)
watch(() => d.update, (o) => {
  if (o) commit.value = !!sys.value?.git.is_repo
})

async function run(spec: Parameters<typeof actions.start>[0], close: () => void) {
  busy.value = true
  const job = await actions.start(spec, { open: true })
  busy.value = false
  if (job) close()
}

// Retour arrière : génération précédant l'active.
const gens = ref<Generation[] | null>(null)
const gensError = ref<string | null>(null)
watch(() => d.rollback, async (o) => {
  if (!o) return
  gens.value = null
  gensError.value = null
  try {
    gens.value = (await api.get<{ generations: Generation[] }>('/api/generations')).generations
  }
  catch (e) {
    gensError.value = errorText(e)
  }
})
const current = computed(() => gens.value?.find(g => g.current) ?? null)
const previous = computed(() => {
  if (!gens.value || !current.value) return null
  return gens.value.filter(g => g.number < current.value!.number).sort((a, b) => b.number - a.number)[0] ?? null
})
</script>

<template>
  <ApplyDialog v-model:open="d.apply" />

  <UiDialog v-model:open="d.upgrade" title="Mettre à niveau" description="Mise à jour de tous les inputs du dépôt système, puis application.">
    <ul class="grid gap-2 text-sm text-muted">
      <li>1. <span class="text-fg">nix flake update</span> en utilisateur ;</li>
      <li>2. application (switch) par l'assistant privilégié ;</li>
      <li>3. en cas d'échec, retour à la génération précédente et restauration de flake.lock.</li>
    </ul>
    <p v-if="pending && pending.length" class="mt-3 text-sm">
      {{ plural(pending.length, 'input sera mis à jour', 'inputs seront mis à jour') }} d'après la dernière vérification.
    </p>
    <template #footer>
      <button type="button" class="btn" @click="d.upgrade = false">
        Annuler
      </button>
      <button type="button" class="btn btn-primary" :disabled="busy || actions.privilegedBusy.value" @click="run({ kind: 'upgrade' }, () => (d.upgrade = false))">
        Mettre à niveau
      </button>
    </template>
  </UiDialog>

  <UiDialog v-model:open="d.update" title="Mettre à jour le dépôt système" :description="sys ? tildify(sys.path) : undefined">
    <template v-if="pending === null">
      <p class="text-sm text-muted">
        Pas encore vérifié : tous les inputs seront avancés à leur dernière révision.
      </p>
    </template>
    <template v-else-if="pending.length === 0">
      <p class="text-sm text-muted">
        La dernière vérification n'a trouvé aucune mise à jour. Vous pouvez quand même relancer nix flake update.
      </p>
    </template>
    <ul v-else class="divide-y divide-line rounded-lg border border-line">
      <li v-for="c in pending" :key="c.name" class="flex items-center gap-3 px-3 py-2 text-sm">
        <span class="min-w-0 flex-1 truncate font-medium">{{ c.name }}</span>
        <RevChange :change="c" />
      </li>
    </ul>
    <div v-if="sys?.git.is_repo" class="mt-4">
      <UiCheckbox v-model="commit" label="Commiter flake.lock ensuite (message généré)" />
      <p v-if="sys.git.dirty.length" class="mt-1.5 pl-6 text-xs text-muted">
        {{ plural(sys.git.dirty.length, 'autre fichier modifié reste', 'autres fichiers modifiés restent') }} hors du commit.
      </p>
    </div>
    <template #footer>
      <button type="button" class="btn" @click="d.update = false">
        Annuler
      </button>
      <button type="button" class="btn btn-primary" :disabled="busy || !!actions.busyJob()" @click="run({ kind: 'update', commit: commit && !!sys?.git.is_repo }, () => (d.update = false))">
        Mettre à jour
      </button>
    </template>
  </UiDialog>

  <UiDialog v-model:open="d.rollback" title="Revenir à la génération précédente">
    <ErrorNote v-if="gensError" :message="gensError" compact />
    <div v-else-if="!gens" class="grid gap-2">
      <div class="skeleton h-4 w-2/3" />
      <div class="skeleton h-4 w-1/2" />
    </div>
    <p v-else-if="!previous" class="text-sm text-muted">
      Aucune génération ne précède la génération active.
    </p>
    <div v-else class="grid gap-3 text-sm">
      <p>
        Le système repassera de la génération <strong class="tnum">{{ current?.number }}</strong> à la
        génération <strong class="tnum">{{ previous.number }}</strong> du {{ formatDateTime(previous.date) }}<span v-if="previous.nixos_version"> (NixOS {{ previous.nixos_version }})</span>, activée tout de suite et au démarrage.
      </p>
      <p class="text-muted">
        Les droits système seront demandés. L'opération ne peut pas être annulée une fois lancée.
      </p>
    </div>
    <template #footer>
      <button type="button" class="btn" @click="d.rollback = false">
        Annuler
      </button>
      <button type="button" class="btn btn-primary" :disabled="busy || !previous || actions.privilegedBusy.value" @click="run({ kind: 'rollback' }, () => (d.rollback = false))">
        Revenir à la génération {{ previous?.number ?? '' }}
      </button>
    </template>
  </UiDialog>

  <CommandPalette v-model:open="d.palette" />
  <ShortcutsDialog v-model:open="d.shortcuts" />
</template>
