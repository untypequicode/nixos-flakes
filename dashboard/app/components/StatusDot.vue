<script setup lang="ts">
import type { Tone } from '~/utils/labels'

const props = withDefaults(defineProps<{ tone: Tone, pulse?: boolean, size?: number }>(), { pulse: false, size: 8 })
const color = computed(() => ({
  ok: 'var(--ok)',
  warn: 'var(--warn)',
  error: 'var(--err)',
  info: 'var(--info)',
  neutral: 'var(--fg-subtle)',
})[props.tone])
</script>

<template>
  <span
    aria-hidden="true"
    class="inline-block shrink-0 rounded-full"
    :class="pulse ? 'motion-safe:animate-[pulse-dot_1.6s_ease-in-out_infinite]' : ''"
    :style="{ width: `${size}px`, height: `${size}px`, background: color, boxShadow: `0 0 0 3px color-mix(in oklch, ${color} 18%, transparent)` }"
  />
</template>
