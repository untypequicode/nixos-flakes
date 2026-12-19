<script setup lang="ts">
import { RadioGroupIndicator, RadioGroupItem, RadioGroupRoot } from 'reka-ui'
import type { Change, RepoDetail } from '~/utils/types'

const props = defineProps<{ repo: RepoDetail, lockChanges: Change[] | null }>()
const open = defineModel<boolean>('open', { required: true })
const actions = useActions()
const mode = ref<'lock' | 'all'>('lock')
const message = ref('')
const busy = ref(false)

const canLock = computed(() => props.repo.git.lock_dirty)
const canAll = computed(() => props.repo.git.dirty.length > 0 || props.repo.git.lock_dirty)

function defaultMessage() {
  return mode.value === 'lock' ? lockCommitMessage(props.lockChanges ?? []) : ''
}
watch(open, (o) => {
  if (!o) return
  touched.value = false
  mode.value = canLock.value && !props.repo.git.dirty.length ? 'lock' : 'all'
  message.value = defaultMessage()
})
watch(mode, () => (message.value = defaultMessage()))

const empty = computed(() => mode.value === 'all' && !message.value.trim())
const touched = ref(false)
const invalid = computed(() => touched.value && empty.value)

async function submit() {
  touched.value = true
  if (empty.value) return
  busy.value = true
  const spec = mode.value === 'all'
    ? { kind: 'commit' as const, repo: props.repo.id, all: true, message: message.value }
    : { kind: 'commit' as const, repo: props.repo.id, message: message.value.trim() || undefined }
  const job = await actions.start(spec)
  busy.value = false
  if (job) open.value = false
}
</script>

<template>
  <UiDialog v-model:open="open" title="Commit" :description="tildify(repo.path)" width="560px">
    <form id="commit-form" class="grid gap-4" @submit.prevent="submit">
      <RadioGroupRoot v-model="mode" class="grid gap-2 sm:grid-cols-2" aria-label="Contenu du commit">
        <RadioGroupItem
          value="lock"
          :disabled="!canLock"
          class="group flex items-start gap-2.5 rounded-lg border border-line px-3 py-2.5 text-left transition-colors hover:bg-surface-2 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:border-accent data-[state=checked]:bg-accent-soft"
        >
          <span class="mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-line-strong bg-surface group-data-[state=checked]:border-accent"><RadioGroupIndicator class="size-2 rounded-full bg-accent" /></span>
          <span><span class="block text-sm font-medium">flake.lock seulement</span><span class="block text-xs text-muted">Après une mise à jour, message généré.</span></span>
        </RadioGroupItem>
        <RadioGroupItem
          value="all"
          :disabled="!canAll"
          class="group flex items-start gap-2.5 rounded-lg border border-line px-3 py-2.5 text-left transition-colors hover:bg-surface-2 disabled:cursor-not-allowed disabled:opacity-50 data-[state=checked]:border-accent data-[state=checked]:bg-accent-soft"
        >
          <span class="mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-line-strong bg-surface group-data-[state=checked]:border-accent"><RadioGroupIndicator class="size-2 rounded-full bg-accent" /></span>
          <span><span class="block text-sm font-medium">Toutes les modifications</span><span class="block text-xs text-muted">Avant une mise à jour, pour partir d'un arbre propre.</span></span>
        </RadioGroupItem>
      </RadioGroupRoot>
      <div v-if="mode === 'all' && repo.git.dirty.length">
        <div class="label">
          Fichiers inclus
        </div>
        <ul class="mono max-h-32 overflow-y-auto rounded-md border border-line bg-log px-3 py-2 text-xs leading-5">
          <li v-for="f in repo.git.dirty" :key="f" class="truncate">
            {{ f }}
          </li>
          <li v-if="repo.git.lock_dirty">
            flake.lock
          </li>
        </ul>
      </div>
      <div>
        <label class="label" for="commit-msg">Message</label>
        <textarea id="commit-msg" v-model="message" @blur="touched = true" rows="6" class="field mono" :aria-invalid="invalid" :placeholder="mode === 'all' ? 'Décrivez les modifications' : 'flake.lock : mise à jour des inputs'" spellcheck="false" />
        <p v-if="invalid" class="mt-1.5 text-xs text-err-text">
          Un message est obligatoire pour commiter toutes les modifications.
        </p>
      </div>
    </form>
    <template #footer>
      <button type="button" class="btn" @click="open = false">
        Annuler
      </button>
      <button type="submit" form="commit-form" class="btn btn-primary" :disabled="busy || invalid || !!repo.job">
        Commiter
      </button>
    </template>
  </UiDialog>
</template>
