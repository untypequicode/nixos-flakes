<script setup lang="ts">
import { ToastClose, ToastDescription, ToastProvider, ToastRoot, ToastTitle, ToastViewport } from 'reka-ui'
import IconX from '~icons/lucide/x'

const { toasts, remove } = useToasts()
</script>

<template>
  <ToastProvider swipe-direction="right" :duration="6000" label="Notification">
    <ToastRoot
      v-for="t in toasts"
      :key="t.id"
      class="anim-toast panel flex items-start gap-3 px-3.5 py-3 !shadow-pop"
      @update:open="(o: boolean) => !o && remove(t.id)"
    >
      <StatusDot :tone="t.tone" class="mt-1.5" />
      <div class="min-w-0 flex-1">
        <ToastTitle class="text-sm font-medium">
          {{ t.title }}
        </ToastTitle>
        <ToastDescription v-if="t.body" class="mt-0.5 line-clamp-3 text-sm text-muted [overflow-wrap:anywhere]">
          {{ t.body }}
        </ToastDescription>
        <NuxtLink v-if="t.to" :to="t.to" class="link mt-1 inline-block text-sm" @click="remove(t.id)">
          Voir le job
        </NuxtLink>
      </div>
      <ToastClose class="btn btn-ghost btn-sm btn-icon -mr-1.5 -mt-1" aria-label="Fermer">
        <IconX />
      </ToastClose>
    </ToastRoot>
    <ToastViewport class="fixed bottom-4 right-4 z-[60] flex w-[min(380px,calc(100vw-32px))] flex-col gap-2 outline-none" />
  </ToastProvider>
</template>
