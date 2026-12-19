<script setup lang="ts">
// Aperçu des modifications d'un fichier de config avant écriture (diff unifié).
defineProps<{ changes: { file: string, diff: string }[], nixChecked: boolean }>()

function cls(l: string) {
  if (l.startsWith('+++') || l.startsWith('---')) return 'text-subtle'
  if (l.startsWith('+')) return 'bg-ok-soft text-ok-text'
  if (l.startsWith('-')) return 'bg-err-soft text-err-text'
  if (l.startsWith('@@')) return 'text-accent-text'
  return 'text-muted'
}
</script>

<template>
  <div class="grid gap-3">
    <div v-for="c in changes" :key="c.file" class="overflow-hidden rounded-lg border border-line">
      <div class="mono border-b border-line bg-surface-2 px-3 py-1.5 text-xs font-medium">
        {{ c.file }}
      </div>
      <pre class="max-h-72 overflow-auto bg-log py-1.5 text-xs leading-5"><span v-for="(l, i) in c.diff.split('\n')" :key="i" class="block px-3" :class="cls(l)">{{ l || ' ' }}</span></pre>
    </div>
    <p class="text-xs" :class="nixChecked ? 'text-ok-text' : 'text-muted'">
      {{ nixChecked ? 'Syntaxe Nix vérifiée.' : 'Syntaxe Nix non vérifiée (nix-instantiate indisponible).' }}
    </p>
  </div>
</template>
