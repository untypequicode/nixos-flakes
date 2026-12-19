// Client HTTP de l'API du démon : même origine, cookie de session, JSON partout.
// Les requêtes modifiantes portent toujours `Content-Type: application/json`, même sans corps.

export class ApiError extends Error {
  readonly status: number
  readonly piste: string | null

  constructor(status: number, message: string, piste: string | null = null) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.piste = piste
  }
}

type Method = 'GET' | 'POST' | 'PUT' | 'DELETE'

interface Hooks {
  /** Appelé sur toute réponse 401 (session expirée : démon redémarré). */
  onUnauthorized?: () => void
  /** Appelé quand le démon ne répond plus (erreur réseau). */
  onUnreachable?: () => void
  /** Appelé sur toute réponse reçue. */
  onReachable?: () => void
}

const hooks: Hooks = {}

export function setApiHooks(h: Hooks): void {
  Object.assign(hooks, h)
}

/** Message et piste d'une réponse d'erreur, au format `{error, piste}` ou en texte brut. */
export function parseErrorBody(status: number, text: string): { message: string, piste: string | null } {
  try {
    const v = JSON.parse(text) as { error?: unknown, piste?: unknown }
    if (typeof v.error === 'string') {
      return { message: v.error, piste: typeof v.piste === 'string' ? v.piste : null }
    }
  }
  catch {
    // corps non JSON (rejet d'extraction, proxy…)
  }
  const t = text.trim()
  if (t && t.length < 300 && !t.startsWith('<')) return { message: t, piste: null }
  return { message: `le démon a répondu ${status}`, piste: null }
}

export async function request<T>(method: Method, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const init: RequestInit = { method, credentials: 'same-origin', signal, headers: { Accept: 'application/json' } }
  if (method !== 'GET') {
    init.headers = { 'Accept': 'application/json', 'Content-Type': 'application/json' }
    init.body = JSON.stringify(body ?? {})
  }
  let res: Response
  try {
    res = await fetch(path, init)
  }
  catch (e) {
    if ((e as Error).name === 'AbortError') throw e
    hooks.onUnreachable?.()
    throw new ApiError(0, 'le démon ne répond pas', 'vérifiez que le service nixos-flakes-daemon tourne (systemctl --user status nixos-flakes-daemon).')
  }
  hooks.onReachable?.()
  if (res.status === 401) hooks.onUnauthorized?.()
  const text = await res.text()
  if (!res.ok) {
    const { message, piste } = parseErrorBody(res.status, text)
    throw new ApiError(res.status, message, piste)
  }
  const type = res.headers.get('content-type') ?? ''
  return (type.includes('application/json') ? JSON.parse(text) : text) as T
}

export const api = {
  get: <T>(path: string, signal?: AbortSignal) => request<T>('GET', path, undefined, signal),
  post: <T>(path: string, body?: unknown) => request<T>('POST', path, body),
  put: <T>(path: string, body?: unknown) => request<T>('PUT', path, body),
  del: <T>(path: string, body?: unknown) => request<T>('DELETE', path, body),
}

/** Message lisible d'une erreur quelconque. */
export function errorText(e: unknown): string {
  if (e instanceof ApiError) return e.message
  if (e instanceof Error) return e.message
  return String(e)
}
