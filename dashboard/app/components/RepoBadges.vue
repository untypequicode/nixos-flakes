<script setup lang="ts">
import type { Repo } from '~/utils/types'

defineProps<{ repo: Repo }>()
</script>

<template>
  <span class="flex flex-wrap items-center gap-1.5">
    <Badge v-if="repo.job" tone="info" dot>en cours</Badge>
    <Badge v-if="repo.error" tone="error">erreur</Badge>
    <Badge v-else-if="repo.updates?.length" tone="warn" class="tnum">{{ plural(repo.updates.length, 'mise à jour', 'mises à jour') }}</Badge>
    <Badge v-else-if="repo.updates && (repo.role === 'system' || repo.role === 'tracked')" tone="ok">à jour</Badge>
    <Badge v-if="repo.git.dirty.length || repo.git.lock_dirty">modifié</Badge>
  </span>
</template>
