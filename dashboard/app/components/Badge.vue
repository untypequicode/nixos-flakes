<script setup lang="ts">
import type { Tone } from '~/utils/labels'

withDefaults(defineProps<{ tone?: Tone, dot?: boolean }>(), { tone: 'neutral', dot: false })
</script>

<template>
  <span class="badge" :data-tone="tone">
    <span v-if="dot" class="badge-dot" aria-hidden="true" />
    <slot />
  </span>
</template>

<style scoped>
.badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 20px;
  padding: 0 7px;
  border-radius: 999px;
  font-size: 11.5px;
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
  background: var(--surface-3);
  color: var(--fg-muted);
}
.badge[data-tone="ok"] { background: var(--ok-soft); color: var(--ok-text); }
.badge[data-tone="warn"] { background: var(--warn-soft); color: var(--warn-text); }
.badge[data-tone="error"] { background: var(--err-soft); color: var(--err-text); }
.badge[data-tone="info"] { background: var(--info-soft); color: var(--info-text); }
.badge-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: currentColor;
}
</style>
