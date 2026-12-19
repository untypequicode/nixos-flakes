<script setup lang="ts">
defineProps<{ title: string, body?: string }>()
</script>

<template>
  <div class="flex flex-col items-center justify-center px-6 py-10 text-center">
    <div v-if="$slots.icon" class="mb-3 text-subtle [&>svg]:size-6">
      <slot name="icon" />
    </div>
    <p class="text-sm font-medium">
      {{ title }}
    </p>
    <p v-if="body" class="mt-1 max-w-sm text-sm text-muted">
      {{ body }}
    </p>
    <div v-if="$slots.default" class="mt-4 flex gap-2">
      <slot />
    </div>
  </div>
</template>
