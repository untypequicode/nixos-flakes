// Notifications éphémères du tableau de bord (rendues par <AppToasts> avec Reka Toast).
import { reactive } from 'vue'
import type { Tone } from '~/utils/labels'
import { ApiError, errorText } from '~/utils/api'

export interface Toast {
  id: number
  tone: Tone
  title: string
  body?: string | null
  /** Lien interne (ex. page du job). */
  to?: string
}

const toasts = reactive<Toast[]>([])
let seq = 0

export function useToasts() {
  return {
    toasts,
    push(t: Omit<Toast, 'id'>): void {
      toasts.push({ ...t, id: ++seq })
      if (toasts.length > 4) toasts.shift()
    },
    remove(id: number): void {
      const i = toasts.findIndex(t => t.id === id)
      if (i >= 0) toasts.splice(i, 1)
    },
    /** Erreur d'API : message et piste. */
    error(title: string, e: unknown): void {
      const piste = e instanceof ApiError ? e.piste : null
      toasts.push({ id: ++seq, tone: 'error', title, body: piste ? `${errorText(e)} — ${piste}` : errorText(e) })
      if (toasts.length > 4) toasts.shift()
    },
  }
}
