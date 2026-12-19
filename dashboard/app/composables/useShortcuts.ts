// Raccourcis clavier globaux : Ctrl/⌘K, ?, V, séquences « G puis lettre ».
const GO: Record<string, string> = { o: '/', d: '/depots', j: '/jobs', g: '/generations', p: '/paquets', r: '/reglages' }

export function isTyping(el: EventTarget | null): boolean {
  const t = el as HTMLElement | null
  if (!t) return false
  return t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName)
}

export function useShortcuts() {
  const d = useDialogs()
  const router = useRouter()
  const actions = useActions()
  let pendingG = 0

  function onKey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault()
      d.palette = !d.palette
      return
    }
    if (e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || isTyping(e.target)) return
    if (document.querySelector('[role="dialog"]')) return
    const k = e.key.toLowerCase()
    if (pendingG && Date.now() - pendingG < 1200) {
      pendingG = 0
      const to = GO[k]
      if (to) {
        e.preventDefault()
        void router.push(to)
      }
      return
    }
    if (k === 'g') {
      pendingG = Date.now()
      return
    }
    if (e.key === '?') {
      e.preventDefault()
      d.shortcuts = true
    }
    else if (k === 'v' && !actions.checkingAll.value) {
      e.preventDefault()
      void actions.start({ kind: 'check' })
    }
  }

  onMounted(() => window.addEventListener('keydown', onKey))
  onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
}
