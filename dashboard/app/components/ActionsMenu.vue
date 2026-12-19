<script setup lang="ts">
// Menu « … » : actions secondaires (Reka DropdownMenu).
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuSeparator, DropdownMenuTrigger } from 'reka-ui'
import type { Component } from 'vue'
import IconMore from '~icons/lucide/ellipsis'

export interface MenuItem {
  label: string
  icon?: Component
  disabled?: boolean
  danger?: boolean
  separator?: boolean
  run: () => void
}

defineProps<{ items: MenuItem[], label?: string, ghost?: boolean }>()
</script>

<template>
  <DropdownMenuRoot :modal="false">
    <DropdownMenuTrigger class="btn btn-icon" :class="ghost ? 'btn-ghost data-[state=open]:bg-surface-3' : ''" :aria-label="label ?? 'Plus d\'actions'">
      <IconMore />
    </DropdownMenuTrigger>
    <DropdownMenuPortal>
      <DropdownMenuContent align="end" :side-offset="4" class="anim-pop panel z-50 min-w-[220px] p-1 !shadow-pop">
        <template v-for="(i, k) in items" :key="k">
          <DropdownMenuSeparator v-if="i.separator" class="my-1 h-px bg-line" />
          <DropdownMenuItem
            :disabled="i.disabled"
            class="flex h-8 cursor-pointer items-center gap-2.5 rounded-md px-2.5 text-sm outline-none data-[disabled]:cursor-not-allowed data-[highlighted]:bg-surface-3 data-[disabled]:opacity-45"
            :class="i.danger ? 'text-err-text' : ''"
            @select="i.run"
          >
            <component :is="i.icon" v-if="i.icon" class="size-4 text-muted" aria-hidden="true" />
            {{ i.label }}
          </DropdownMenuItem>
        </template>
      </DropdownMenuContent>
    </DropdownMenuPortal>
  </DropdownMenuRoot>
</template>
