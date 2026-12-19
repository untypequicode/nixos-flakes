<script setup lang="ts">
// Révision actuelle → nouvelle (dates en infobulle).
import type { Change } from '~/utils/types'
import IconArrow from '~icons/lucide/arrow-right'

defineProps<{ change: Change }>()
</script>

<template>
  <span class="inline-flex items-center gap-1.5 text-xs">
    <template v-if="change.old_rev === null">
      <Badge tone="ok">ajouté</Badge>
      <code class="text-fg" :title="formatFull(change.new_date)">{{ shortRev(change.new_rev) }}</code>
    </template>
    <template v-else-if="change.new_rev === null">
      <Badge tone="error">retiré</Badge>
      <code class="text-muted line-through" :title="formatFull(change.old_date)">{{ shortRev(change.old_rev) }}</code>
    </template>
    <template v-else>
      <code class="text-muted" :title="formatFull(change.old_date)">{{ shortRev(change.old_rev) }}</code>
      <span v-if="change.old_date" class="hidden text-subtle sm:inline">{{ formatDate(change.old_date) }}</span>
      <IconArrow class="size-3 text-subtle" aria-label="vers" />
      <code class="font-medium text-fg" :title="formatFull(change.new_date)">{{ shortRev(change.new_rev) }}</code>
      <span v-if="change.new_date" class="hidden text-muted sm:inline">{{ formatDate(change.new_date) }}</span>
    </template>
  </span>
</template>
