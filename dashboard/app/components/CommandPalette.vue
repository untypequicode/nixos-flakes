<script setup lang="ts">
import { DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle, VisuallyHidden } from 'reka-ui'
import IconSearch from '~icons/lucide/search'
import IconEnter from '~icons/lucide/corner-down-left'

const open = defineModel<boolean>('open', { required: true })
const commands = useCommands()
const query = ref('')
const active = ref(0)
const listEl = ref<HTMLElement | null>(null)

const filtered = computed(() => commands.value.filter(c => matchCommand(c, query.value)))
const groups = computed(() => {
  const out: { name: string, items: { cmd: typeof filtered.value[number], index: number }[] }[] = []
  filtered.value.forEach((cmd, index) => {
    let g = out.find(x => x.name === cmd.group)
    if (!g) out.push((g = { name: cmd.group, items: [] }))
    g.items.push({ cmd, index })
  })
  return out
})

watch(open, (o) => {
  if (o) {
    query.value = ''
    active.value = 0
  }
})
watch(query, () => (active.value = firstEnabled(0, 1)))

function firstEnabled(from: number, dir: 1 | -1): number {
  const n = filtered.value.length
  for (let k = 0; k < n; k++) {
    const i = (from + dir * k + n) % n
    if (!filtered.value[i]?.disabled) return i
  }
  return 0
}

function move(dir: 1 | -1) {
  active.value = firstEnabled(active.value + dir, dir)
  nextTick(() => listEl.value?.querySelector(`[data-index="${active.value}"]`)?.scrollIntoView({ block: 'nearest' }))
}

function runAt(i: number) {
  const c = filtered.value[i]
  if (!c || c.disabled) return
  open.value = false
  c.run()
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'ArrowDown' || (e.ctrlKey && e.key === 'n')) {
    e.preventDefault()
    move(1)
  }
  else if (e.key === 'ArrowUp' || (e.ctrlKey && e.key === 'p')) {
    e.preventDefault()
    move(-1)
  }
  else if (e.key === 'Enter') {
    e.preventDefault()
    runAt(active.value)
  }
}
</script>

<template>
  <DialogRoot v-model:open="open">
    <DialogPortal>
      <DialogOverlay class="anim-overlay fixed inset-0 z-40 bg-[var(--overlay)]" />
      <DialogContent class="anim-pop panel fixed left-1/2 top-[10vh] z-50 flex max-h-[min(560px,76vh)] w-[calc(100vw-32px)] max-w-[600px] -translate-x-1/2 flex-col overflow-hidden !shadow-pop focus:outline-none">
        <VisuallyHidden>
          <DialogTitle>Palette de commandes</DialogTitle>
          <DialogDescription>Tapez pour filtrer, flèches pour choisir, Entrée pour lancer.</DialogDescription>
        </VisuallyHidden>
        <div class="flex items-center gap-2.5 border-b border-line px-4">
          <IconSearch class="size-4 shrink-0 text-subtle" aria-hidden="true" />
          <input
            v-model="query"
            type="text"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-list"
            :aria-activedescendant="filtered.length ? `cmd-${active}` : undefined"
            aria-autocomplete="list"
            placeholder="Commande, page, dépôt…"
            class="h-12 min-w-0 flex-1 bg-transparent text-base outline-none placeholder:text-subtle"
            autofocus
            @keydown="onKey"
          >
          <kbd class="kbd">Échap</kbd>
        </div>
        <div id="palette-list" ref="listEl" role="listbox" aria-label="Commandes" class="min-h-0 flex-1 overflow-y-auto p-1.5">
          <p v-if="!filtered.length" class="px-3 py-8 text-center text-sm text-muted">
            Aucune commande ne correspond à « {{ query }} ».
          </p>
          <div v-for="g in groups" :key="g.name" role="group" :aria-label="g.name" class="mb-1 last:mb-0">
            <div class="px-2.5 pb-1 pt-2 text-2xs font-medium text-subtle">
              {{ g.name }}
            </div>
            <div
              v-for="{ cmd, index } in g.items"
              :id="`cmd-${index}`"
              :key="cmd.id"
              role="option"
              :data-index="index"
              :aria-selected="index === active"
              :aria-disabled="cmd.disabled || undefined"
              class="flex h-9 cursor-pointer items-center gap-2.5 rounded-md px-2.5 text-sm aria-disabled:cursor-not-allowed aria-disabled:opacity-45"
              :class="index === active ? 'bg-surface-3 text-fg' : 'text-fg'"
              @pointermove="!cmd.disabled && (active = index)"
              @click="runAt(index)"
            >
              <component :is="cmd.icon" class="size-4 shrink-0 text-muted" aria-hidden="true" />
              <span class="truncate">{{ cmd.label }}</span>
              <span v-if="cmd.hint" class="min-w-0 truncate text-xs text-subtle">{{ cmd.hint }}</span>
              <span class="ml-auto flex shrink-0 items-center gap-1">
                <template v-if="cmd.keys">
                  <kbd v-for="k in cmd.keys" :key="k" class="kbd">{{ k }}</kbd>
                </template>
                <IconEnter v-if="index === active && !cmd.disabled" class="size-3.5 text-subtle" aria-hidden="true" />
              </span>
            </div>
          </div>
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
