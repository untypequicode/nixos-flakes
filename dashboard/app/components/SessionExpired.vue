<script setup lang="ts">
import IconLock from '~icons/lucide/lock-keyhole'
</script>

<template>
  <main class="flex min-h-dvh items-center justify-center px-4">
    <div class="w-full max-w-md text-center">
      <div class="mx-auto mb-5 flex size-11 items-center justify-center rounded-xl bg-surface-3 text-muted">
        <IconLock class="size-5" aria-hidden="true" />
      </div>
      <h1 class="text-xl font-semibold tracking-[-0.015em]">
        Session expirée
      </h1>
      <p class="mt-2 text-sm text-muted">
        Le démon a redémarré et ne reconnaît plus cette page. Rouvrez le tableau de bord depuis un terminal,
        l'entrée de bureau « Gestion des flakes » ou l'icône d'état.
      </p>
      <div class="mt-5 inline-flex items-center gap-2 rounded-lg border border-line bg-surface px-4 py-2.5">
        <code class="text-sm">nixos-flakes open</code>
      </div>
    </div>
  </main>
</template>
