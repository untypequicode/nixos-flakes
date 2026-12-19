<script setup lang="ts">
import type { Job } from '~/utils/types'
import { JOB_STATE_LABEL, ORIGIN_LABEL, isActive, jobTone } from '~/utils/labels'
import IconChevron from '~icons/lucide/chevron-right'

const props = defineProps<{ job: Job, showRepo?: boolean }>()
const live = useLive()
const active = computed(() => isActive(props.job.state))
const elapsed = computed(() => {
  const j = props.job
  const start = j.started_at ?? j.created_at
  const end = j.finished_at ?? live.now.value
  return formatDuration(end - start)
})
</script>

<template>
  <NuxtLink :to="`/jobs/${job.id}`" class="group flex items-center gap-3 px-3.5 py-2.5 transition-colors hover:bg-surface-2">
    <StatusDot :tone="jobTone(job.state)" :pulse="job.state === 'running'" />
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-2">
        <span class="max-w-[75%] shrink-0 truncate text-sm font-medium">{{ job.label }}</span>
        <span v-if="showRepo && job.repo" class="hidden min-w-0 truncate text-xs text-subtle sm:inline">{{ tildify(job.repo) }}</span>
      </div>
      <div class="mt-0.5 truncate text-xs text-muted">
        <template v-if="active">
          {{ job.state === 'queued' ? 'En attente d\'une autre opération privilégiée' : (progressLine(job.progress) || 'En cours') }}
        </template>
        <template v-else>
          {{ JOB_STATE_LABEL[job.state] }} · {{ relativeTime(job.finished_at ?? job.created_at, live.now.value) }}
          <template v-if="job.state === 'succeeded' && job.summary"> · {{ job.summary }}</template>
          <template v-else-if="job.error"> · {{ job.error }}</template>
        </template>
      </div>
      <ProgressBar v-if="job.state === 'running'" class="mt-2" thin :percent="job.progress.percent" :label="job.label" />
    </div>
    <span class="hidden shrink-0 text-right text-xs text-subtle sm:block">
      <span class="tnum block">{{ elapsed }}</span>
      <span class="block">{{ ORIGIN_LABEL[job.origin] ?? job.origin }}</span>
    </span>
    <IconChevron class="size-4 shrink-0 text-subtle opacity-0 transition-opacity group-hover:opacity-100" aria-hidden="true" />
  </NuxtLink>
</template>
