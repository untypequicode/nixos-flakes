<script setup lang="ts">
// Flocon de l'icône d'état : même couleur que dans la zone de notification.
import type { Tone } from '~/utils/labels'

const props = withDefaults(defineProps<{ tone: Tone, size?: number }>(), { size: 28 })
const fg = computed(() => ({ ok: 'var(--ok)', warn: 'var(--warn)', error: 'var(--err)', info: 'var(--info)', neutral: 'var(--fg-subtle)' })[props.tone])
const arms = [0, 60, 120, 180, 240, 300]
</script>

<template>
  <span
    class="inline-flex shrink-0 items-center justify-center rounded-lg transition-colors duration-300"
    :style="{ width: `${size}px`, height: `${size}px`, background: `color-mix(in oklch, ${fg} 16%, transparent)`, color: fg }"
    aria-hidden="true"
  >
    <svg :width="size * 0.68" :height="size * 0.68" viewBox="0 0 256 256" fill="none" stroke="currentColor" stroke-width="20" stroke-linecap="round" stroke-linejoin="round">
      <g v-for="a in arms" :key="a" :transform="`rotate(${a} 128 128)`">
        <path d="M128 128V30" />
        <path d="M104 60L128 80L152 60" />
      </g>
    </svg>
  </span>
</template>
