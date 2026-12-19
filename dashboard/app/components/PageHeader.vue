<script setup lang="ts">
defineProps<{ title: string, subtitle?: string }>()
</script>

<template>
  <header class="mb-5 flex flex-wrap items-end gap-x-4 gap-y-3">
    <div class="w-full min-w-0 sm:w-auto sm:flex-1">
      <h1 class="text-xl font-semibold tracking-[-0.015em]">
        {{ title }}
      </h1>
      <p v-if="subtitle || $slots.subtitle" class="mt-0.5 text-sm text-muted">
        <slot name="subtitle">
          {{ subtitle }}
        </slot>
      </p>
    </div>
    <div v-if="$slots.actions" class="flex flex-wrap items-center gap-2">
      <slot name="actions" />
    </div>
  </header>
</template>
