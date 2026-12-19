<script setup lang="ts">
import { DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle, VisuallyHidden } from 'reka-ui'
import IconMenu from '~icons/lucide/menu'
import IconSearch from '~icons/lucide/search'
import IconOff from '~icons/lucide/unplug'
import { stateTone } from '~/utils/labels'

const live = useLive()
const d = useDialogs()
const route = useRoute()
useShortcuts()

const tone = computed(() => (live.state.status ? stateTone(live.state.status.daemon.state) : 'neutral'))
watch(() => route.fullPath, () => (d.nav = false))
</script>

<template>
  <div class="min-h-dvh lg:grid lg:grid-cols-[236px_minmax(0,1fr)]">
    <a href="#contenu" class="sr-only z-50 rounded-md bg-surface px-3 py-2 focus:not-sr-only focus:fixed focus:left-3 focus:top-3">Aller au contenu</a>
    <aside class="sticky top-0 hidden h-dvh border-r border-line bg-sidebar lg:block">
      <AppSidebar />
    </aside>

    <!-- Barre compacte (téléphone, tablette) -->
    <header class="sticky top-0 z-30 flex h-12 items-center gap-2 border-b border-line bg-sidebar/95 px-3 backdrop-blur lg:hidden">
      <button type="button" class="btn btn-ghost btn-icon" aria-label="Ouvrir la navigation" @click="d.nav = true">
        <IconMenu />
      </button>
      <NuxtLink to="/" class="flex min-w-0 flex-1 items-center gap-2">
        <AppMark :tone="tone" :size="24" />
        <span class="truncate text-sm font-semibold">Gestion des flakes</span>
      </NuxtLink>
      <button type="button" class="btn btn-ghost btn-icon" aria-label="Palette de commandes" @click="d.palette = true">
        <IconSearch />
      </button>
    </header>
    <DialogRoot v-model:open="d.nav">
      <DialogPortal>
        <DialogOverlay class="anim-overlay fixed inset-0 z-40 bg-[var(--overlay)] lg:hidden" />
        <DialogContent class="anim-drawer fixed inset-y-0 left-0 z-50 w-[min(300px,86vw)] border-r border-line bg-sidebar shadow-pop focus:outline-none lg:hidden">
          <VisuallyHidden>
            <DialogTitle>Navigation</DialogTitle>
            <DialogDescription>Pages du tableau de bord</DialogDescription>
          </VisuallyHidden>
          <AppSidebar @navigate="d.nav = false" />
        </DialogContent>
      </DialogPortal>
    </DialogRoot>

    <main id="contenu" class="min-w-0">
      <div v-if="live.state.connection === 'down'" role="status" class="flex items-center gap-2.5 border-b border-[color-mix(in_srgb,var(--err)_30%,transparent)] bg-err-soft px-4 py-2 text-sm text-err-text sm:px-6">
        <IconOff class="size-4 shrink-0" aria-hidden="true" />
        <span class="min-w-0 flex-1">Le démon ne répond pas. Les données affichées peuvent être anciennes ; reconnexion automatique.</span>
        <button type="button" class="btn btn-sm" @click="live.retry()">
          Réessayer
        </button>
      </div>
      <div class="mx-auto w-full max-w-[1180px] px-4 pb-16 pt-5 sm:px-6 lg:px-8 lg:pt-7">
        <slot />
      </div>
    </main>
    <GlobalDialogs />
  </div>
</template>
