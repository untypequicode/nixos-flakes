<script setup lang="ts">
// Erreur au format de l'API : message, piste, et une action pour réessayer.
import IconAlert from '~icons/lucide/circle-alert'

defineProps<{ message: string, piste?: string | null, retry?: () => void, compact?: boolean }>()
</script>

<template>
  <div role="alert" class="flex items-start gap-2.5 rounded-lg border border-[color-mix(in_srgb,var(--err)_30%,transparent)] bg-err-soft text-sm" :class="compact ? 'px-3 py-2' : 'px-4 py-3'">
    <IconAlert class="mt-0.5 size-4 shrink-0 text-err-text" aria-hidden="true" />
    <div class="min-w-0 flex-1">
      <p class="font-medium text-err-text [overflow-wrap:anywhere]">
        {{ message }}
      </p>
      <p v-if="piste" class="mt-0.5 text-muted [overflow-wrap:anywhere]">
        {{ piste }}
      </p>
    </div>
    <button v-if="retry" type="button" class="btn btn-sm shrink-0" @click="retry">
      Réessayer
    </button>
  </div>
</template>
