<script setup lang="ts">
import { clampPercent } from '~/utils/format'
import type { Tone } from '~/utils/labels'

const props = withDefaults(defineProps<{ percent: number | null, tone?: Tone, label?: string, thin?: boolean }>(), { tone: 'info', thin: false })
const pc = computed(() => clampPercent(props.percent))
const color = computed(() => ({ ok: 'var(--ok)', warn: 'var(--warn)', error: 'var(--err)', info: 'var(--accent)', neutral: 'var(--fg-subtle)' })[props.tone])
</script>

<template>
  <div
    role="progressbar"
    :aria-label="label ?? 'Progression'"
    aria-valuemin="0"
    aria-valuemax="100"
    :aria-valuenow="pc ?? undefined"
    class="relative w-full overflow-hidden rounded-full bg-surface-3"
    :class="thin ? 'h-1' : 'h-1.5'"
  >
    <div
      v-if="pc !== null"
      class="h-full rounded-full transition-[width] duration-300 ease-out"
      :style="{ width: `${pc}%`, background: color }"
    />
    <div
      v-else
      class="absolute inset-y-0 left-0 w-2/5 rounded-full motion-safe:animate-[indeterminate_1.4s_var(--ease-out)_infinite] motion-reduce:w-full motion-reduce:opacity-40"
      :style="{ background: color }"
    />
  </div>
</template>
