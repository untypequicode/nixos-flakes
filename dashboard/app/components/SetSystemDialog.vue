<script setup lang="ts">
import type { Repo } from '~/utils/types'

const props = defineProps<{ repo: Repo | null }>()
const open = defineModel<boolean>('open', { required: true })
const roles = useRepoRoles()
const attr = ref('')
const invalid = computed(() => attr.value !== '' && !/^[A-Za-z0-9_][A-Za-z0-9._-]*$/.test(attr.value))
watch(open, o => o && (attr.value = ''))

async function submit() {
  if (!props.repo || invalid.value) return
  if (await roles.setRole(props.repo, 'system', attr.value || undefined)) open.value = false
}
</script>

<template>
  <UiDialog v-model:open="open" title="Définir comme système" :description="repo ? tildify(repo.path) : undefined">
    <form id="set-system" class="grid gap-4" @submit.prevent="submit">
      <p class="text-sm text-muted">
        Ce dépôt flake deviendra le dépôt système : vérifié, mis à jour et proposé à l'application. L'ancien dépôt système redevient suivi.
      </p>
      <div>
        <label class="label" for="attr">Configuration <span class="font-normal text-subtle">(nixosConfigurations.&lt;nom&gt;)</span></label>
        <input id="attr" v-model.trim="attr" class="field mono" placeholder="nom d'hôte de la machine" :aria-invalid="invalid" autocomplete="off" spellcheck="false">
        <p v-if="invalid" class="mt-1.5 text-xs text-err-text">
          Lettres, chiffres, « . », « _ » et « - » seulement.
        </p>
      </div>
      <p class="rounded-md bg-surface-2 px-3 py-2 text-xs text-muted">
        L'application par l'assistant privilégié lit toujours la configuration NixOS (services.nixos-flakes.flakePath) : gardez-les cohérents.
      </p>
    </form>
    <template #footer>
      <button type="button" class="btn" @click="open = false">
        Annuler
      </button>
      <button type="submit" form="set-system" class="btn btn-primary" :disabled="invalid || roles.pending.value !== null">
        Définir comme système
      </button>
    </template>
  </UiDialog>
</template>
