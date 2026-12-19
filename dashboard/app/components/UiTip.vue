<script setup lang="ts">
import { TooltipArrow, TooltipContent, TooltipPortal, TooltipRoot, TooltipTrigger } from 'reka-ui'

defineProps<{ text: string, kbd?: string[], side?: 'top' | 'bottom' | 'left' | 'right' }>()
</script>

<template>
  <TooltipRoot>
    <TooltipTrigger as-child>
      <slot />
    </TooltipTrigger>
    <TooltipPortal>
      <TooltipContent
        :side="side ?? 'top'"
        :side-offset="6"
        class="anim-pop z-50 flex max-w-xs items-center gap-2 rounded-md bg-fg px-2 py-1 text-xs font-medium text-bg shadow-pop"
      >
        {{ text }}
        <span v-if="kbd" class="flex gap-0.5 opacity-70">
          <kbd v-for="k in kbd" :key="k" class="font-sans">{{ k }}</kbd>
        </span>
        <TooltipArrow class="fill-fg" :width="8" :height="4" />
      </TooltipContent>
    </TooltipPortal>
  </TooltipRoot>
</template>
