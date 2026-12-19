<script setup lang="ts">
import { api } from '~/utils/api'
import type { RepoDetail, TimerInfo } from '~/utils/types'
import { OUTCOME_LABEL, SOURCE_LABEL, outcomeTone, stateTone } from '~/utils/labels'
import IconCheck from '~icons/lucide/refresh-cw'
import IconUpdate from '~icons/lucide/download'
import IconApply from '~icons/lucide/play'
import IconUpgrade from '~icons/lucide/circle-arrow-up'
import IconSync from '~icons/lucide/arrow-down-up'
import IconTerminal from '~icons/lucide/terminal'
import IconRollback from '~icons/lucide/undo-2'
import IconBranch from '~icons/lucide/git-branch'
import IconChevron from '~icons/lucide/chevron-right'
import IconPause from '~icons/lucide/circle-pause'
import IconResume from '~icons/lucide/circle-play'
import IconRepos from '~icons/lucide/folder-git-2'

useHead({ title: 'Vue d\'ensemble · Gestion des flakes' })

const live = useLive()
const actions = useActions()
const d = useDialogs()
const toasts = useToasts()

const status = computed(() => live.state.status)
const daemon = computed(() => status.value?.daemon ?? null)
const sysInfo = computed(() => status.value?.system_repo ?? null)
const sys = computed(() => live.systemRepo.value)
const tone = computed(() => (daemon.value ? stateTone(daemon.value.state) : 'neutral'))
const sysBusy = computed(() => actions.busyJob())
const priv = computed(() => actions.privilegedBusy.value)

// Détail du dépôt système (avance / retard), relu quand les dépôts changent.
const detail = useResource(
  async (signal) => {
    const id = sysInfo.value?.id
    return id ? (await api.get<{ repo: RepoDetail }>(`/api/repos/${id}`, signal)).repo : null
  },
  [() => sysInfo.value?.id, () => live.state.reposVersion],
)

const headline = computed(() => {
  const s = daemon.value
  if (!s) return ''
  if (s.checking && s.state !== 'error') return 'Vérification en cours…'
  switch (s.state) {
    case 'up_to_date': return 'Le système est à jour'
    case 'updates': return s.updates > 1 ? `${s.updates} mises à jour disponibles` : '1 mise à jour disponible'
    case 'error': return 'Une erreur demande votre attention'
    default: return 'Pas encore vérifié'
  }
})

// Dépôts suivis avec des mises à jour ou une erreur (le dépôt système est détaillé à part).
const others = computed(() => (live.state.repos ?? []).filter(r => r.role === 'tracked' && (r.error || (r.updates?.length ?? 0) > 0)))

const recent = computed(() => live.jobs.value.filter(j => j.state !== 'queued' && j.state !== 'running').slice(0, 4))

const timer = computed<TimerInfo | null>(() => status.value?.auto_upgrade ?? null)
const timerBusy = ref(false)
async function toggleTimer(active: boolean) {
  timerBusy.value = true
  try {
    const r = await api.post<{ auto_upgrade: TimerInfo }>('/api/auto-upgrade', { active })
    if (live.state.status) live.state.status.auto_upgrade = r.auto_upgrade
    toasts.push({ tone: 'ok', title: active ? 'Mise à niveau automatique reprise' : 'Mise à niveau automatique suspendue', body: active ? null : 'Jusqu\'à la prochaine session.' })
  }
  catch (e) {
    toasts.error('Minuteur inchangé', e)
  }
  finally {
    timerBusy.value = false
  }
}

const more = computed(() => [
  { label: 'Ouvrir un terminal', icon: IconTerminal, disabled: !sysInfo.value, run: () => void actions.openTerminal() },
  { label: 'Revenir à la génération précédente…', icon: IconRollback, disabled: priv.value, run: () => (d.rollback = true) },
])
</script>

<template>
  <div>
    <PageHeader title="Vue d'ensemble">
      <template #subtitle>
        <span v-if="sysInfo" class="flex min-w-0 gap-1.5">
          <span class="shrink-0">Dépôt système</span>
          <code class="truncate text-fg" :title="sysInfo.path">{{ tildify(sysInfo.path) }}</code>
        </span>
        <template v-else-if="status">
          Aucun dépôt système défini
        </template>
      </template>
      <template v-if="status" #actions>
        <UiTip text="Vérifier le dépôt système et les dépôts suivis" :kbd="['V']">
          <button type="button" class="btn" :disabled="actions.checkingAll.value" @click="actions.start({ kind: 'check' })">
            <IconCheck :class="actions.checkingAll.value ? 'spin' : ''" />Vérifier
          </button>
        </UiTip>
        <button type="button" class="btn" :disabled="!sysInfo || !!sysBusy" @click="d.update = true">
          <IconUpdate />Mettre à jour
        </button>
        <button type="button" class="btn" :disabled="!sysInfo || !!sysBusy" @click="actions.start({ kind: 'sync' })">
          <IconSync />Synchroniser
        </button>
        <button type="button" class="btn" :disabled="!sysInfo || priv" @click="d.upgrade = true">
          <IconUpgrade />Mettre à niveau
        </button>
        <button type="button" class="btn btn-primary" :disabled="!sysInfo || priv" @click="d.apply = true">
          <IconApply />Appliquer
        </button>
        <ActionsMenu :items="more" />
      </template>
    </PageHeader>

    <!-- Chargement initial -->
    <div v-if="!status" class="grid gap-4 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]" aria-busy="true">
      <div class="panel h-56 p-5">
        <div class="skeleton h-5 w-1/2" />
        <div class="skeleton mt-3 h-4 w-1/3" />
      </div>
      <div class="panel h-56 p-5">
        <div class="skeleton h-4 w-2/3" />
      </div>
    </div>

    <div v-else class="grid grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
      <div class="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4">
        <ErrorNote v-if="status.config_error" :message="`Configuration illisible : ${status.config_error}`" :piste="`Corrigez ${status.config_path}.`" />

        <!-- État -->
        <section class="panel" aria-labelledby="etat-titre">
          <div class="flex items-start gap-3.5 p-5">
            <AppMark :tone="tone" :size="40" />
            <div class="min-w-0 flex-1">
              <h2 id="etat-titre" class="text-lg font-semibold tracking-[-0.01em]">
                {{ headline }}
              </h2>
              <p class="mt-0.5 text-sm text-muted">
                <template v-if="daemon?.checked_at">
                  Vérifié <span :title="formatFull(daemon.checked_at)">{{ relativeTime(daemon.checked_at, live.now.value) }}</span>
                  <template v-if="others.length && daemon.state === 'updates'"> · dans {{ others.length + (sys?.updates?.length ? 1 : 0) }} dépôts</template>
                </template>
                <template v-else>
                  Aucune vérification depuis le démarrage du démon
                </template>
              </p>
              <p v-if="daemon?.message && daemon.state === 'error'" class="mt-3 text-sm text-err-text [overflow-wrap:anywhere]">
                {{ daemon.message }}
              </p>
            </div>
          </div>
          <template v-if="sys?.updates?.length">
            <div class="flex items-center border-t border-line px-5 py-2 text-xs font-medium text-muted">
              <span class="flex-1">Inputs du dépôt système</span>
              <NuxtLink :to="`/depots/${sys.id}`" class="link">
                Choisir les inputs
              </NuxtLink>
            </div>
            <ul class="border-t border-line">
              <li v-for="c in sys.updates" :key="c.name" class="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-5 py-2 last:border-b-0">
                <span class="min-w-0 flex-1 truncate text-sm font-medium">{{ c.name }}</span>
                <RevChange :change="c" />
              </li>
            </ul>
          </template>
          <p v-else-if="sys?.updates" class="border-t border-line px-5 py-3 text-sm text-muted">
            Tous les inputs du dépôt système sont à leur dernière révision.
          </p>
          <div v-else-if="sys?.error" class="border-t border-line px-5 py-3">
            <ErrorNote compact :message="sys.error" />
          </div>
          <template v-if="others.length">
            <div class="border-t border-line px-5 py-2 text-xs font-medium text-muted">
              Dépôts suivis
            </div>
            <ul class="border-t border-line">
              <li v-for="r in others" :key="r.id" class="border-b border-line last:border-b-0">
                <NuxtLink :to="`/depots/${r.id}`" class="flex items-center gap-3 px-5 py-2 transition-colors hover:bg-surface-2">
                  <span class="min-w-0 flex-1 truncate text-sm font-medium">{{ r.name }}</span>
                  <Badge v-if="r.error" tone="error">erreur</Badge>
                  <Badge v-else tone="warn" class="tnum">{{ plural(r.updates?.length ?? 0, 'mise à jour', 'mises à jour') }}</Badge>
                  <IconChevron class="size-4 text-subtle" aria-hidden="true" />
                </NuxtLink>
              </li>
            </ul>
          </template>
        </section>

        <!-- Jobs -->
        <section class="panel" aria-labelledby="jobs-titre">
          <div class="panel-head">
            <h2 id="jobs-titre" class="panel-title flex-1">
              Jobs
            </h2>
            <NuxtLink to="/jobs" class="link text-xs">
              Tout voir
            </NuxtLink>
          </div>
          <div v-if="live.activeJobs.value.length" class="divide-y divide-line">
            <JobRow v-for="j in live.activeJobs.value" :key="j.id" :job="j" show-repo />
          </div>
          <p v-else class="px-3.5 py-3 text-sm text-muted">
            Aucun job en cours.
          </p>
          <template v-if="recent.length">
            <div class="border-t border-line px-3.5 pb-1 pt-2.5 text-xs font-medium text-subtle">
              Récents
            </div>
            <div class="divide-y divide-line">
              <JobRow v-for="j in recent" :key="j.id" :job="j" show-repo />
            </div>
          </template>
        </section>
      </div>

      <div class="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-4">
        <!-- Dépôt système -->
        <section class="panel" aria-labelledby="sys-titre">
          <div class="panel-head">
            <h2 id="sys-titre" class="panel-title flex-1">
              Dépôt système
            </h2>
            <NuxtLink v-if="sysInfo" :to="`/depots/${sysInfo.id}`" class="btn btn-ghost btn-sm -mr-1.5">
              Détails<IconChevron />
            </NuxtLink>
          </div>
          <EmptyState
            v-if="!sysInfo"
            title="Aucun dépôt système"
            body="Choisissez le dépôt flake qui décrit cette machine, ou définissez services.nixos-flakes.flakePath dans la configuration NixOS."
          >
            <template #icon>
              <IconRepos />
            </template>
            <NuxtLink to="/depots" class="btn">
              Choisir un dépôt
            </NuxtLink>
          </EmptyState>
          <dl v-else class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-2 px-4 py-3.5 text-sm">
            <dt class="text-muted">
              Chemin
            </dt>
            <dd class="mono truncate" :title="sysInfo.path">
              {{ tildify(sysInfo.path) }}
            </dd>
            <dt class="text-muted">
              Configuration
            </dt>
            <dd class="mono truncate">
              {{ sysInfo.attr ?? status.helper_target?.attr ?? 'nom d\'hôte' }}
            </dd>
            <dt class="text-muted">
              Provenance
            </dt>
            <dd class="truncate">
              {{ SOURCE_LABEL[sysInfo.source] ?? sysInfo.source }}
            </dd>
            <template v-if="sys?.git.is_repo">
              <dt class="text-muted">
                Branche
              </dt>
              <dd class="flex min-w-0 items-center gap-1.5">
                <IconBranch class="size-3.5 shrink-0 text-subtle" aria-hidden="true" />
                <span class="mono truncate">{{ sys.git.branch ?? 'HEAD détachée' }}</span>
              </dd>
              <dt class="text-muted">
                Arbre
              </dt>
              <dd class="flex flex-wrap gap-1.5">
                <Badge v-if="!sys.git.dirty.length && !sys.git.lock_dirty" tone="ok">
                  propre
                </Badge>
                <Badge v-if="sys.git.dirty.length" tone="warn">
                  {{ plural(sys.git.dirty.length, 'fichier modifié', 'fichiers modifiés') }}
                </Badge>
                <Badge v-if="sys.git.lock_dirty" tone="warn">
                  flake.lock modifié
                </Badge>
              </dd>
              <dt class="text-muted">
                Amont
              </dt>
              <dd class="min-w-0">
                <span v-if="detail.data.value?.sync" class="tnum">
                  <template v-if="!detail.data.value.sync.upstream">pas d'amont</template>
                  <template v-else-if="!detail.data.value.sync.ahead && !detail.data.value.sync.behind">synchronisé</template>
                  <template v-else>
                    <span v-if="detail.data.value.sync.behind" class="text-warn-text">{{ detail.data.value.sync.behind }} en retard</span>
                    <span v-if="detail.data.value.sync.ahead && detail.data.value.sync.behind"> · </span>
                    <span v-if="detail.data.value.sync.ahead">{{ detail.data.value.sync.ahead }} en avance</span>
                  </template>
                </span>
                <span v-else-if="detail.loading.value" class="skeleton inline-block h-3.5 w-24 align-middle" />
                <span v-else class="text-muted">—</span>
              </dd>
            </template>
            <template v-else-if="sys">
              <dt class="text-muted">
                Git
              </dt>
              <dd class="text-muted">
                pas un dépôt git
              </dd>
            </template>
          </dl>
          <div v-if="sysInfo" class="flex flex-wrap gap-2 border-t border-line px-4 py-3">
            <button type="button" class="btn btn-sm" @click="actions.openTerminal()">
              <IconTerminal />Ouvrir un terminal
            </button>
          </div>
          <p v-if="status.helper_target && sysInfo && status.helper_target.repo !== sysInfo.path" class="border-t border-line bg-warn-soft px-4 py-2.5 text-xs text-warn-text">
            L'application utilise {{ tildify(status.helper_target.repo) }} (configuration NixOS), pas ce dépôt.
          </p>
        </section>

        <!-- Mise à niveau automatique -->
        <section class="panel" aria-labelledby="auto-titre">
          <div class="panel-head">
            <h2 id="auto-titre" class="panel-title flex-1">
              Mise à niveau automatique
            </h2>
            <Badge v-if="timer?.installed" :tone="timer.active ? 'ok' : 'neutral'" dot>
              {{ timer.active ? 'active' : 'suspendue' }}
            </Badge>
          </div>
          <div class="grid gap-3 px-4 py-3.5 text-sm">
            <div>
              <div class="text-xs text-muted">
                Dernière exécution
              </div>
              <div v-if="daemon?.upgrade" class="mt-1">
                <div class="flex flex-wrap items-center gap-2">
                  <Badge :tone="outcomeTone(daemon.upgrade.outcome)">
                    {{ OUTCOME_LABEL[daemon.upgrade.outcome] }}
                  </Badge>
                  <span class="text-muted" :title="formatFull(daemon.upgrade.finished_at)">{{ relativeTime(daemon.upgrade.finished_at, live.now.value) }}</span>
                </div>
                <p v-if="daemon.upgrade.message" class="mt-1.5 line-clamp-3 text-muted [overflow-wrap:anywhere]">
                  {{ daemon.upgrade.message }}
                </p>
              </div>
              <div v-else class="mt-1 text-muted">
                Aucune pour l'instant.
              </div>
            </div>
            <div v-if="timer?.installed" class="flex flex-wrap items-center gap-3 border-t border-line pt-3">
              <div class="min-w-0 flex-1">
                <div class="text-xs text-muted">
                  Prochaine exécution
                </div>
                <div class="mt-0.5" :title="formatFull(timer.next_run)">
                  <template v-if="!timer.active">
                    Suspendue jusqu'à la prochaine session
                  </template>
                  <template v-else-if="timer.next_run">
                    {{ relativeTime(timer.next_run, live.now.value) }} · {{ formatDateTime(timer.next_run) }}
                  </template>
                  <template v-else>
                    Non planifiée
                  </template>
                </div>
              </div>
              <button v-if="timer.active" type="button" class="btn btn-sm" :disabled="timerBusy" @click="toggleTimer(false)">
                <IconPause />Suspendre
              </button>
              <button v-else type="button" class="btn btn-sm" :disabled="timerBusy" @click="toggleTimer(true)">
                <IconResume />Reprendre
              </button>
            </div>
            <p v-else class="border-t border-line pt-3 text-muted">
              Minuteur non installé : définissez <code class="text-fg">services.nixos-flakes.interval</code> pour mettre à niveau périodiquement.
            </p>
          </div>
        </section>

        <ErrorNote v-if="status.dashboard.error" :message="status.dashboard.error" :piste="status.dashboard.piste" />
      </div>
    </div>
  </div>
</template>
