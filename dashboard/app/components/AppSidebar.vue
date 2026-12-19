<script setup lang="ts">
import IconHome from '~icons/lucide/layout-dashboard'
import IconRepos from '~icons/lucide/folder-git-2'
import IconJobs from '~icons/lucide/activity'
import IconGens from '~icons/lucide/history'
import IconPkg from '~icons/lucide/package'
import IconSettings from '~icons/lucide/settings'
import IconSearch from '~icons/lucide/search'
import IconKeyboard from '~icons/lucide/keyboard'
import { stateText, stateTone } from '~/utils/labels'

const emit = defineEmits<{ navigate: [] }>()
const live = useLive()
const d = useDialogs()
const route = useRoute()

const daemon = computed(() => live.state.status?.daemon ?? null)
const tone = computed(() => (daemon.value ? stateTone(daemon.value.state) : 'neutral'))
const reposWithUpdates = computed(() => (live.state.repos ?? []).filter(r => (r.role === 'system' || r.role === 'tracked') && (r.updates?.length ?? 0) > 0).length)
const running = computed(() => live.activeJobs.value)
const mod = computed(() => (typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'))

const nav = computed(() => [
  { to: '/', label: 'Vue d\'ensemble', icon: IconHome, exact: true },
  { to: '/depots', label: 'Dépôts', icon: IconRepos, count: reposWithUpdates.value, tone: 'warn' as const },
  { to: '/jobs', label: 'Jobs', icon: IconJobs, count: running.value.length, tone: 'info' as const },
  { to: '/generations', label: 'Générations', icon: IconGens },
  { to: '/paquets', label: 'Paquets', icon: IconPkg },
  { to: '/reglages', label: 'Réglages', icon: IconSettings },
])

function isCurrent(to: string, exact?: boolean) {
  return exact ? route.path === to : route.path === to || route.path.startsWith(`${to}/`)
}

const first = computed(() => running.value[0] ?? null)
</script>

<template>
  <nav class="flex h-full min-w-0 flex-col gap-1 px-3 pb-3 pt-3.5" aria-label="Navigation principale">
    <NuxtLink to="/" class="mb-2 flex items-center gap-2.5 rounded-md px-1.5 py-1" @click="emit('navigate')">
      <AppMark :tone="tone" :size="30" />
      <span class="min-w-0">
        <span class="block truncate text-sm font-semibold leading-tight">Gestion des flakes</span>
        <span class="flex items-center gap-1.5 truncate text-xs text-muted">
          <template v-if="daemon">{{ stateText(daemon) }}<template v-if="daemon.checked_at"> · {{ relativeTime(daemon.checked_at, live.now.value) }}</template></template>
          <template v-else>Connexion…</template>
        </span>
      </span>
    </NuxtLink>

    <button type="button" class="mb-2 flex h-8 items-center gap-2 rounded-md border border-line bg-surface px-2.5 text-sm text-subtle shadow-card transition-colors hover:border-line-strong hover:text-muted" @click="d.palette = true">
      <IconSearch class="size-3.5" aria-hidden="true" />
      <span class="flex-1 text-left">Rechercher…</span>
      <span class="flex gap-0.5"><kbd class="kbd">{{ mod }}</kbd><kbd class="kbd">K</kbd></span>
    </button>

    <ul class="grid gap-px">
      <li v-for="item in nav" :key="item.to">
        <NuxtLink
          :to="item.to"
          class="group flex h-8 items-center gap-2.5 rounded-md px-2 text-sm transition-colors"
          :class="isCurrent(item.to, item.exact) ? 'bg-surface-3 font-medium text-fg' : 'text-muted hover:bg-surface-2 hover:text-fg'"
          :aria-current="isCurrent(item.to, item.exact) ? 'page' : undefined"
          @click="emit('navigate')"
        >
          <component :is="item.icon" class="size-4 shrink-0" :class="isCurrent(item.to, item.exact) ? 'text-fg' : 'text-subtle group-hover:text-muted'" aria-hidden="true" />
          <span class="flex-1 truncate">{{ item.label }}</span>
          <Badge v-if="item.count" :tone="item.tone" class="tnum">
            {{ item.count }}
          </Badge>
        </NuxtLink>
      </li>
    </ul>

    <div class="mt-auto grid min-w-0 grid-cols-[minmax(0,1fr)] gap-2">
      <NuxtLink v-if="first" :to="`/jobs/${first.id}`" class="panel block min-w-0 overflow-hidden px-3 py-2.5 transition-colors hover:border-line-strong" @click="emit('navigate')">
        <span class="flex items-center gap-2 text-xs">
          <StatusDot tone="info" pulse :size="6" />
          <span class="min-w-0 flex-1 truncate font-medium">{{ first.label }}</span>
          <span v-if="running.length > 1" class="text-subtle">+{{ running.length - 1 }}</span>
        </span>
        <span class="mt-1 block truncate text-xs text-muted">{{ first.state === 'queued' ? 'En attente' : (progressLine(first.progress) || 'En cours') }}</span>
        <ProgressBar class="mt-2" thin :percent="first.state === 'queued' ? 0 : first.progress.percent" :label="first.label" />
      </NuxtLink>
      <div class="flex items-center gap-2 px-1.5 text-xs text-subtle">
        <StatusDot :tone="live.state.connection === 'open' ? 'ok' : live.state.connection === 'down' ? 'error' : 'neutral'" :size="6" />
        <span class="flex-1 truncate">{{ live.state.connection === 'open' ? 'Démon connecté' : live.state.connection === 'down' ? 'Démon injoignable' : 'Connexion…' }}<template v-if="live.state.status"> · v{{ live.state.status.version }}</template></span>
        <button type="button" class="btn btn-ghost btn-sm btn-icon" aria-label="Raccourcis clavier" @click="d.shortcuts = true">
          <IconKeyboard />
        </button>
      </div>
    </div>
  </nav>
</template>
