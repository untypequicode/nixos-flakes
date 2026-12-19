<script setup lang="ts">
const open = defineModel<boolean>('open', { required: true })
const mod = computed(() => (typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl'))
const groups = computed(() => [
  { name: 'Général', items: [
    { keys: [mod.value, 'K'], label: 'Palette de commandes' },
    { keys: ['?'], label: 'Cette aide' },
    { keys: ['V'], label: 'Vérifier les mises à jour' },
    { keys: ['/'], label: 'Rechercher (Paquets)' },
  ] },
  { name: 'Navigation', items: [
    { keys: ['G', 'O'], label: 'Vue d\'ensemble' },
    { keys: ['G', 'D'], label: 'Dépôts' },
    { keys: ['G', 'J'], label: 'Jobs' },
    { keys: ['G', 'G'], label: 'Générations' },
    { keys: ['G', 'P'], label: 'Paquets' },
    { keys: ['G', 'R'], label: 'Réglages' },
  ] },
  { name: 'Journal d\'un job', items: [
    { keys: ['F'], label: 'Suivre la fin du journal' },
  ] },
])
</script>

<template>
  <UiDialog v-model:open="open" title="Raccourcis clavier" width="520px">
    <div class="grid gap-5 sm:grid-cols-2">
      <section v-for="g in groups" :key="g.name">
        <h3 class="mb-2 text-xs font-medium text-subtle">
          {{ g.name }}
        </h3>
        <ul class="grid gap-1.5">
          <li v-for="i in g.items" :key="i.label" class="flex items-center justify-between gap-3 text-sm">
            <span>{{ i.label }}</span>
            <span class="flex gap-1"><kbd v-for="k in i.keys" :key="k" class="kbd">{{ k }}</kbd></span>
          </li>
        </ul>
      </section>
    </div>
  </UiDialog>
</template>
