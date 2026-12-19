<script setup lang="ts">
import { DialogClose, DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from 'reka-ui'
import IconX from '~icons/lucide/x'

withDefaults(defineProps<{ title: string, description?: string, width?: string }>(), { width: '480px' })
const open = defineModel<boolean>('open', { required: true })
</script>

<template>
  <DialogRoot v-model:open="open">
    <DialogPortal>
      <DialogOverlay class="anim-overlay fixed inset-0 z-40 bg-[var(--overlay)]" />
      <DialogContent
        class="anim-pop panel fixed left-1/2 top-[12vh] z-50 flex max-h-[80vh] w-[calc(100vw-32px)] -translate-x-1/2 flex-col !shadow-pop focus:outline-none"
        :style="{ maxWidth: width }"
      >
        <div class="flex items-start gap-3 px-5 pb-1 pt-4">
          <div class="min-w-0 flex-1">
            <DialogTitle class="text-lg font-semibold tracking-[-0.01em]">
              {{ title }}
            </DialogTitle>
            <DialogDescription v-if="description" class="mt-1 text-sm text-muted">
              {{ description }}
            </DialogDescription>
          </div>
          <DialogClose class="btn btn-ghost btn-sm btn-icon -mr-2 -mt-0.5" aria-label="Fermer">
            <IconX />
          </DialogClose>
        </div>
        <div class="min-h-0 flex-1 overflow-y-auto px-5 py-3">
          <slot />
        </div>
        <div v-if="$slots.footer" class="flex flex-wrap items-center justify-end gap-2 border-t border-line px-5 py-3">
          <slot name="footer" />
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
