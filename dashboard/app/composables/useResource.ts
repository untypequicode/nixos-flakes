// Ressource REST relue quand ses dépendances changent : données, chargement, erreur.
import { ref, shallowRef, watch, onScopeDispose } from 'vue'
import type { WatchSource } from 'vue'
import { ApiError, errorText } from '~/utils/api'

export function useResource<T>(fetcher: (signal: AbortSignal) => Promise<T>, deps: WatchSource[] = []) {
  const data = shallowRef<T | null>(null)
  const error = ref<string | null>(null)
  const piste = ref<string | null>(null)
  const loading = ref(false)
  let ctrl: AbortController | null = null

  async function refresh(): Promise<void> {
    ctrl?.abort()
    const c = new AbortController()
    ctrl = c
    loading.value = true
    try {
      const v = await fetcher(c.signal)
      if (c.signal.aborted) return
      data.value = v
      error.value = null
      piste.value = null
    }
    catch (e) {
      if (c.signal.aborted || (e as Error).name === 'AbortError') return
      error.value = errorText(e)
      piste.value = e instanceof ApiError ? e.piste : null
    }
    finally {
      if (ctrl === c) loading.value = false
    }
  }

  watch(deps, () => void refresh(), { immediate: true })
  onScopeDispose(() => ctrl?.abort())

  return { data, error, piste, loading, refresh }
}
