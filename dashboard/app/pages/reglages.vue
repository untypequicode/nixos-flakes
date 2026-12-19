<script setup lang="ts">
import { api, ApiError } from '~/utils/api'
import type { Settings, TokenInfo } from '~/utils/types'
import type { ThemeChoice } from '~/composables/useTheme'
import IconPlus from '~icons/lucide/plus'
import IconX from '~icons/lucide/x'
import IconSun from '~icons/lucide/sun'
import IconMoon from '~icons/lucide/moon'
import IconMonitor from '~icons/lucide/monitor'
import IconKey from '~icons/lucide/key-round'
import IconRestart from '~icons/lucide/rotate-ccw'

useHead({ title: 'Réglages · Gestion des flakes' })

const theme = useTheme()
const toasts = useToasts()
const res = useResource(signal => api.get<Settings>('/api/settings', signal))
const s = computed(() => res.data.value)

// Copie éditable.
const roots = ref<string[]>([])
const newRoot = ref('')
const depth = ref(4)
const interval = ref(60)
const port = ref<string>('')
const browser = ref('')
function load(v: Settings) {
  roots.value = [...v.scan_roots]
  depth.value = v.scan_depth
  interval.value = v.check_interval_minutes
  port.value = v.dashboard_port.configured?.toString() ?? ''
  browser.value = v.browser_command ?? ''
}
watch(s, v => v && load(v), { immediate: true })

const saving = ref<string | null>(null)
const fieldError = ref<{ section: string, message: string, piste: string | null } | null>(null)

async function save(section: string, body: Record<string, unknown>) {
  saving.value = section
  fieldError.value = null
  try {
    const v = await api.put<Settings>('/api/settings', body)
    res.data.value = v
    toasts.push({ tone: 'ok', title: 'Réglages enregistrés' })
  }
  catch (e) {
    fieldError.value = { section, message: errorText(e), piste: e instanceof ApiError ? e.piste : null }
  }
  finally {
    saving.value = null
  }
}

function addRoot() {
  const r = newRoot.value.trim()
  if (r && !roots.value.includes(r)) roots.value.push(r)
  newRoot.value = ''
}
const rootInvalid = computed(() => newRoot.value.trim() !== '' && !/^(\/|~\/|~$)/.test(newRoot.value.trim()))
const reposDirty = computed(() => !!s.value && (JSON.stringify(roots.value) !== JSON.stringify(s.value.scan_roots) || depth.value !== s.value.scan_depth))
const checkDirty = computed(() => !!s.value && interval.value !== s.value.check_interval_minutes)
const dashDirty = computed(() => !!s.value && (port.value !== (s.value.dashboard_port.configured?.toString() ?? '') || browser.value !== (s.value.browser_command ?? '')))
const portInvalid = computed(() => port.value !== '' && !(/^\d+$/.test(port.value) && +port.value >= 1024 && +port.value <= 65535))

const PORT_SOURCE: Record<string, string> = { user: 'réglage utilisateur', system_default: 'configuration NixOS (dashboard.port)', default: 'valeur par défaut' }

// Jeton GitHub : jamais affiché, seulement sa présence et sa provenance.
const token = ref('')
const tokenBusy = ref(false)
const TOKEN_SOURCE: Record<TokenInfo['source'], string> = {
  file: 'fichier de la configuration NixOS (githubTokenFile)',
  dashboard: 'saisi dans le tableau de bord',
  system: 'configuration système',
  none: 'aucun',
}
async function saveToken() {
  if (!token.value.trim()) return
  tokenBusy.value = true
  try {
    const r = await api.put<{ github_token: TokenInfo }>('/api/settings/github-token', { token: token.value.trim() })
    if (res.data.value) res.data.value = { ...res.data.value, github_token: r.github_token }
    token.value = ''
    toasts.push({ tone: 'ok', title: 'Jeton GitHub enregistré' })
  }
  catch (e) {
    toasts.error('Jeton non enregistré', e)
  }
  finally {
    tokenBusy.value = false
  }
}
async function deleteToken() {
  tokenBusy.value = true
  try {
    const r = await api.del<{ github_token: TokenInfo }>('/api/settings/github-token', {})
    if (res.data.value) res.data.value = { ...res.data.value, github_token: r.github_token }
    toasts.push({ tone: 'ok', title: 'Jeton GitHub supprimé' })
  }
  catch (e) {
    toasts.error('Suppression impossible', e)
  }
  finally {
    tokenBusy.value = false
  }
}

const THEMES: { value: ThemeChoice, label: string, icon: typeof IconSun }[] = [
  { value: 'system', label: 'Système', icon: IconMonitor },
  { value: 'light', label: 'Clair', icon: IconSun },
  { value: 'dark', label: 'Sombre', icon: IconMoon },
]
</script>

<template>
  <div class="max-w-3xl">
    <PageHeader title="Réglages">
      <template v-if="s" #subtitle>
        Enregistrés dans <code class="text-fg">{{ tildify(s.config_path) }}</code>
      </template>
    </PageHeader>

    <div class="grid grid-cols-[minmax(0,1fr)] gap-4">
      <!-- Apparence -->
      <section class="panel" aria-labelledby="app-titre">
        <div class="flex flex-wrap items-center gap-4 px-4 py-4">
          <div class="min-w-[14rem] flex-1">
            <h2 id="app-titre" class="panel-title">
              Thème
            </h2>
            <p class="mt-0.5 text-sm text-muted">
              Suit le système par défaut. Choix propre à ce navigateur.
            </p>
          </div>
          <div class="inline-flex rounded-lg border border-line bg-surface-2 p-0.5" role="radiogroup" aria-label="Thème">
            <button
              v-for="t in THEMES"
              :key="t.value"
              type="button"
              role="radio"
              :aria-checked="theme.choice.value === t.value"
              class="flex h-7 items-center gap-1.5 rounded-md px-3 text-sm transition-colors"
              :class="theme.choice.value === t.value ? 'bg-surface font-medium text-fg shadow-card' : 'text-muted hover:text-fg'"
              @click="theme.choice.value = t.value"
            >
              <component :is="t.icon" class="size-3.5" aria-hidden="true" />{{ t.label }}
            </button>
          </div>
        </div>
      </section>

      <ErrorNote v-if="res.error.value && !s" :message="res.error.value" :piste="res.piste.value" :retry="res.refresh" />
      <div v-else-if="!s" class="panel grid gap-3 p-4" aria-busy="true">
        <div class="skeleton h-4 w-40" /><div class="skeleton h-8 w-full" /><div class="skeleton h-8 w-full" />
      </div>

      <template v-else>
        <!-- Dépôts -->
        <section class="panel" aria-labelledby="scan-titre">
          <div class="px-4 pt-4">
            <h2 id="scan-titre" class="panel-title">
              Racines de scan
            </h2>
            <p class="mt-0.5 text-sm text-muted">
              Dossiers où chercher des dépôts flake. Le dépôt système est toujours listé, même hors de ces racines.
            </p>
          </div>
          <div class="grid grid-cols-[minmax(0,1fr)] gap-4 px-4 py-4">
            <ul v-if="roots.length" class="divide-y divide-line rounded-lg border border-line">
              <li v-for="(r, i) in roots" :key="r" class="flex items-center gap-2 py-1 pl-3 pr-1">
                <code class="min-w-0 flex-1 truncate text-sm">{{ r }}</code>
                <button type="button" class="btn btn-ghost btn-sm btn-icon" :aria-label="`Retirer ${r}`" @click="roots.splice(i, 1)">
                  <IconX />
                </button>
              </li>
            </ul>
            <p v-else class="rounded-lg border border-dashed border-line px-3 py-2.5 text-sm text-muted">
              Aucune racine : seul le dépôt système sera listé.
            </p>
            <form class="flex gap-2" @submit.prevent="addRoot">
              <input v-model="newRoot" class="field mono flex-1" placeholder="~/projets ou /srv/flakes" aria-label="Nouvelle racine de scan" :aria-invalid="rootInvalid" spellcheck="false">
              <button type="submit" class="btn" :disabled="!newRoot.trim() || rootInvalid">
                <IconPlus />Ajouter
              </button>
            </form>
            <p v-if="rootInvalid" class="-mt-2 text-xs text-err-text">
              Chemin absolu ou commençant par ~/ attendu.
            </p>
            <div class="flex items-center gap-3">
              <label for="depth" class="text-sm">Profondeur</label>
              <input id="depth" v-model.number="depth" type="number" min="1" max="10" class="field tnum w-20">
              <span class="text-xs text-muted">niveaux de dossiers sous chaque racine (1 à 10)</span>
            </div>
            <ErrorNote v-if="fieldError?.section === 'scan'" compact :message="fieldError.message" :piste="fieldError.piste" />
          </div>
          <div class="flex justify-end gap-2 border-t border-line px-4 py-3">
            <button type="button" class="btn" :disabled="!reposDirty" @click="load(s)">
              Annuler
            </button>
            <button type="button" class="btn btn-primary" :disabled="!reposDirty || saving === 'scan'" @click="save('scan', { scan_roots: roots, scan_depth: depth })">
              Enregistrer
            </button>
          </div>
        </section>

        <!-- Vérifications -->
        <section class="panel" aria-labelledby="check-titre">
          <div class="flex flex-wrap items-center gap-4 px-4 py-4">
            <div class="min-w-[14rem] flex-1">
              <h2 id="check-titre" class="panel-title">
                Vérification périodique
              </h2>
              <p class="mt-0.5 text-sm text-muted">
                Le démon vérifie le dépôt système et les dépôts suivis à cet intervalle. 0 : jamais.
              </p>
            </div>
            <span class="flex items-center gap-2">
              <input id="interval" v-model.number="interval" type="number" min="0" max="10080" class="field tnum w-24" aria-label="Intervalle en minutes">
              <span class="text-sm text-muted">min</span>
            </span>
          </div>
          <ErrorNote v-if="fieldError?.section === 'check'" class="mx-4 mb-3" compact :message="fieldError.message" :piste="fieldError.piste" />
          <div v-if="checkDirty" class="flex justify-end gap-2 border-t border-line px-4 py-3">
            <button type="button" class="btn" @click="interval = s.check_interval_minutes">
              Annuler
            </button>
            <button type="button" class="btn btn-primary" :disabled="saving === 'check'" @click="save('check', { check_interval_minutes: interval })">
              Enregistrer
            </button>
          </div>
        </section>

        <!-- Tableau de bord -->
        <section class="panel" aria-labelledby="dash-titre">
          <div class="px-4 pt-4">
            <h2 id="dash-titre" class="panel-title">
              Tableau de bord
            </h2>
          </div>
          <div class="grid gap-4 px-4 py-4 sm:grid-cols-2">
            <div>
              <label class="label" for="port">Port</label>
              <input id="port" v-model.trim="port" inputmode="numeric" class="field tnum" :placeholder="`${s.dashboard_port.system_default ?? 7319} (par défaut)`" :aria-invalid="portInvalid">
              <p class="mt-1.5 text-xs text-muted">
                Effectif : <span class="tnum text-fg">{{ s.dashboard_port.effective }}</span> ({{ PORT_SOURCE[s.dashboard_port.source] }})<template v-if="s.dashboard_port.listening"> · écoute sur <span class="tnum">{{ s.dashboard_port.listening }}</span></template>
              </p>
              <p v-if="portInvalid" class="mt-1 text-xs text-err-text">
                Entre 1024 et 65535, ou vide pour la valeur par défaut.
              </p>
            </div>
            <div>
              <label class="label" for="browser">Commande du navigateur</label>
              <input id="browser" v-model="browser" class="field mono" placeholder="xdg-open" spellcheck="false">
              <p class="mt-1.5 text-xs text-muted">
                Utilisée par nixos-flakes open ; l'adresse est ajoutée en dernier argument.
              </p>
            </div>
          </div>
          <p v-if="s.dashboard_port.restart_needed" class="mx-4 mb-4 flex items-start gap-2 rounded-md bg-warn-soft px-3 py-2 text-sm text-warn-text">
            <IconRestart class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
            <span>Redémarrez le démon pour écouter sur le port {{ s.dashboard_port.effective }} : <code>systemctl --user restart nixos-flakes-daemon</code>, puis <code>nixos-flakes open</code>.</span>
          </p>
          <ErrorNote v-if="fieldError?.section === 'dash'" class="mx-4 mb-3" compact :message="fieldError.message" :piste="fieldError.piste" />
          <div class="flex justify-end gap-2 border-t border-line px-4 py-3">
            <button type="button" class="btn" :disabled="!dashDirty" @click="load(s)">
              Annuler
            </button>
            <button type="button" class="btn btn-primary" :disabled="!dashDirty || portInvalid || saving === 'dash'" @click="save('dash', { dashboard_port: port === '' ? null : +port, browser_command: browser.trim() || null })">
              Enregistrer
            </button>
          </div>
        </section>

        <!-- Jeton GitHub -->
        <section id="jeton" class="panel scroll-mt-6" aria-labelledby="token-titre">
          <div class="flex flex-wrap items-start gap-3 px-4 pt-4">
            <div class="min-w-[14rem] flex-1">
              <h2 id="token-titre" class="panel-title">
                Jeton GitHub
              </h2>
              <p class="mt-0.5 text-sm text-muted">
                Relève la limite de requêtes de GitHub pendant les vérifications et mises à jour. Il ne figure jamais dans la configuration Nix et n'est jamais réaffiché.
              </p>
            </div>
            <Badge :tone="s.github_token.present ? 'ok' : 'neutral'" dot>
              {{ s.github_token.present ? 'enregistré' : 'absent' }}
            </Badge>
          </div>
          <div class="grid grid-cols-[minmax(0,1fr)] gap-3 px-4 py-4">
            <p class="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-sm">
              <IconKey class="size-4 text-subtle" aria-hidden="true" />
              <span class="text-muted">Provenance :</span> {{ TOKEN_SOURCE[s.github_token.source] }}
              <code v-if="s.github_token.path" class="truncate text-xs text-subtle">{{ s.github_token.path }}</code>
            </p>
            <p v-if="s.github_token.readable === false" class="text-sm text-err-text">
              Le fichier du jeton est illisible pour cet utilisateur.
            </p>
            <template v-if="s.github_token.editable">
              <form class="flex flex-wrap gap-2" @submit.prevent="saveToken">
                <label class="sr-only" for="token">Nouveau jeton</label>
                <input id="token" v-model="token" type="password" class="field mono min-w-0 flex-1" :placeholder="s.github_token.present ? 'Remplacer par un nouveau jeton' : 'ghp_… ou github_pat_…'" autocomplete="off" spellcheck="false">
                <button type="submit" class="btn btn-primary" :disabled="!token.trim() || tokenBusy">
                  Enregistrer
                </button>
                <button v-if="s.github_token.present && s.github_token.source === 'dashboard'" type="button" class="btn" :disabled="tokenBusy" @click="deleteToken">
                  Supprimer
                </button>
              </form>
            </template>
            <p v-else class="rounded-md bg-surface-2 px-3 py-2 text-sm text-muted">
              Fourni par la configuration NixOS : modifiez le fichier désigné par services.nixos-flakes.githubTokenFile.
            </p>
          </div>
        </section>
      </template>
    </div>
  </div>
</template>
