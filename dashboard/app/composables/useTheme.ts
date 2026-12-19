// Thème : suit le système (prefers-color-scheme) sauf choix manuel dans les réglages.
// Le choix est une préférence de ce navigateur (localStorage), appliquée tôt par /theme.js.
import { ref, watch } from 'vue'

export type ThemeChoice = 'system' | 'light' | 'dark'

const KEY = 'nf-theme'

function read(): ThemeChoice {
  try {
    const v = localStorage.getItem(KEY)
    return v === 'light' || v === 'dark' ? v : 'system'
  }
  catch {
    return 'system'
  }
}

const choice = ref<ThemeChoice>(typeof window === 'undefined' ? 'system' : read())

function apply(c: ThemeChoice): void {
  const el = document.documentElement
  if (c === 'system') el.removeAttribute('data-theme')
  else el.setAttribute('data-theme', c)
}

let watching = false

export function useTheme() {
  if (!watching && typeof window !== 'undefined') {
    watching = true
    apply(choice.value)
    watch(choice, (c) => {
      apply(c)
      try {
        if (c === 'system') localStorage.removeItem(KEY)
        else localStorage.setItem(KEY, c)
      }
      catch {
        // stockage indisponible : le choix vaut pour cette page seulement
      }
    })
  }
  return {
    choice,
    /** Bascule clair/sombre à partir du rendu actuel. */
    toggle(): void {
      const dark = choice.value === 'dark'
        || (choice.value === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches)
      choice.value = dark ? 'light' : 'dark'
    },
  }
}
