// Commandes de la palette (Ctrl/⌘K) : navigation, actions sur le dépôt système, dépôts, jobs.
import type { Component } from 'vue'
import IconHome from '~icons/lucide/layout-dashboard'
import IconRepos from '~icons/lucide/folder-git-2'
import IconJobs from '~icons/lucide/activity'
import IconGens from '~icons/lucide/history'
import IconPkg from '~icons/lucide/package'
import IconSettings from '~icons/lucide/settings'
import IconCheck from '~icons/lucide/refresh-cw'
import IconUpdate from '~icons/lucide/download'
import IconApply from '~icons/lucide/play'
import IconUpgrade from '~icons/lucide/circle-arrow-up'
import IconSync from '~icons/lucide/arrow-down-up'
import IconTerminal from '~icons/lucide/terminal'
import IconRollback from '~icons/lucide/undo-2'
import IconTheme from '~icons/lucide/sun-moon'
import IconScan from '~icons/lucide/scan-search'
import IconKeyboard from '~icons/lucide/keyboard'
import { JOB_STATE_LABEL } from '~/utils/labels'

export interface Command {
  id: string
  group: string
  label: string
  hint?: string
  keys?: string[]
  icon: Component
  disabled?: boolean
  run: () => void
}

export function useCommands() {
  const live = useLive()
  const actions = useActions()
  const d = useDialogs()
  const router = useRouter()
  const theme = useTheme()

  return computed<Command[]>(() => {
    const go = (to: string) => () => void router.push(to)
    const hasSystem = !!actions.systemId.value
    const sysBusy = !!actions.busyJob()
    const priv = actions.privilegedBusy.value
    const list: Command[] = [
      { id: 'nav-home', group: 'Aller à', label: 'Vue d\'ensemble', keys: ['G', 'O'], icon: IconHome, run: go('/') },
      { id: 'nav-repos', group: 'Aller à', label: 'Dépôts', keys: ['G', 'D'], icon: IconRepos, run: go('/depots') },
      { id: 'nav-jobs', group: 'Aller à', label: 'Jobs', keys: ['G', 'J'], icon: IconJobs, run: go('/jobs') },
      { id: 'nav-gens', group: 'Aller à', label: 'Générations', keys: ['G', 'G'], icon: IconGens, run: go('/generations') },
      { id: 'nav-pkgs', group: 'Aller à', label: 'Paquets', keys: ['G', 'P'], icon: IconPkg, run: go('/paquets') },
      { id: 'nav-settings', group: 'Aller à', label: 'Réglages', keys: ['G', 'R'], icon: IconSettings, run: go('/reglages') },
      { id: 'check', group: 'Dépôt système', label: 'Vérifier les mises à jour', hint: 'système et dépôts suivis', keys: ['V'], icon: IconCheck, disabled: actions.checkingAll.value, run: () => void actions.start({ kind: 'check' }) },
      { id: 'update', group: 'Dépôt système', label: 'Mettre à jour…', icon: IconUpdate, disabled: !hasSystem || sysBusy, run: () => (d.update = true) },
      { id: 'apply', group: 'Dépôt système', label: 'Appliquer…', icon: IconApply, disabled: !hasSystem || priv, run: () => (d.apply = true) },
      { id: 'upgrade', group: 'Dépôt système', label: 'Mettre à niveau…', icon: IconUpgrade, disabled: !hasSystem || priv, run: () => (d.upgrade = true) },
      { id: 'sync', group: 'Dépôt système', label: 'Synchroniser', hint: 'fetch puis avance rapide', icon: IconSync, disabled: !hasSystem || sysBusy, run: () => void actions.start({ kind: 'sync' }) },
      { id: 'rollback', group: 'Dépôt système', label: 'Revenir à la génération précédente…', icon: IconRollback, disabled: priv, run: () => (d.rollback = true) },
      { id: 'terminal', group: 'Dépôt système', label: 'Ouvrir un terminal', icon: IconTerminal, disabled: !hasSystem, run: () => void actions.openTerminal() },
      { id: 'scan', group: 'Divers', label: 'Scanner les racines', icon: IconScan, run: () => void router.push('/depots?scan=1') },
      { id: 'theme', group: 'Divers', label: 'Basculer le thème clair / sombre', icon: IconTheme, run: () => theme.toggle() },
      { id: 'shortcuts', group: 'Divers', label: 'Raccourcis clavier', keys: ['?'], icon: IconKeyboard, run: () => (d.shortcuts = true) },
    ]
    for (const r of live.state.repos ?? []) {
      if (r.role === 'ignored') continue
      list.push({ id: `repo-${r.id}`, group: 'Dépôts', label: r.name, hint: tildify(r.path), icon: IconRepos, run: go(`/depots/${r.id}`) })
    }
    for (const j of live.jobs.value.slice(0, 8)) {
      list.push({ id: `job-${j.id}`, group: 'Jobs récents', label: j.label, hint: `${JOB_STATE_LABEL[j.state]} · ${relativeTime(j.created_at, live.now.value)}`, icon: IconJobs, run: go(`/jobs/${j.id}`) })
    }
    return list
  })
}

/** Filtre tolérant : chaque mot doit apparaître (sans accents ni casse). */
export function matchCommand(c: Pick<Command, 'label' | 'hint' | 'group'>, query: string): boolean {
  const norm = (s: string) => s.normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase()
  const hay = norm(`${c.label} ${c.hint ?? ''} ${c.group}`)
  return norm(query).split(/\s+/).filter(Boolean).every(w => hay.includes(w))
}
