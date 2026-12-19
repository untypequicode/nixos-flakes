<script setup lang="ts">
import { CheckboxIndicator, CheckboxRoot } from 'reka-ui'
import IconCheck from '~icons/lucide/check'
import IconMinus from '~icons/lucide/minus'

defineProps<{ label?: string, disabled?: boolean }>()
const model = defineModel<boolean | 'indeterminate'>({ default: false })
</script>

<template>
  <label class="flex w-fit cursor-pointer items-center gap-2 text-sm select-none" :class="disabled ? 'cursor-not-allowed opacity-50' : ''">
    <CheckboxRoot
      v-model="model"
      :disabled="disabled"
      class="flex size-4 shrink-0 items-center justify-center rounded-[4px] border border-line-strong bg-surface text-accent-fg transition-colors data-[state=checked]:border-accent data-[state=checked]:bg-accent data-[state=indeterminate]:border-accent data-[state=indeterminate]:bg-accent"
      :aria-label="label ? undefined : $attrs['aria-label'] as string"
    >
      <CheckboxIndicator>
        <IconMinus v-if="model === 'indeterminate'" class="size-3" />
        <IconCheck v-else class="size-3" stroke-width="3" />
      </CheckboxIndicator>
    </CheckboxRoot>
    <span v-if="label || $slots.default"><slot>{{ label }}</slot></span>
  </label>
</template>
