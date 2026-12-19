// `pnpm dev` : relaie /api vers le démon en cours d'exécution, avec son jeton.
// Lit $XDG_RUNTIME_DIR/nixos-flakes/dashboard.json ({url, token, pid}). Sans démon : aucun relais.
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

interface DashboardFile {
  url: string
  token: string
}

export function devProxy(): Record<string, { target: string, changeOrigin: boolean, headers: Record<string, string> }> {
  const runtime = process.env.XDG_RUNTIME_DIR
  const file = process.env.NIXOS_FLAKES_DASHBOARD_FILE
    ?? (runtime ? join(runtime, 'nixos-flakes', 'dashboard.json') : '')
  let d: DashboardFile
  try {
    d = JSON.parse(readFileSync(file, 'utf8')) as DashboardFile
  }
  catch {
    if (process.env.NODE_ENV !== 'production') {
      console.warn(`[nixos-flakes] ${file || 'dashboard.json'} illisible : lancez le démon (nixos-flakes open) pour relayer /api.`)
    }
    return {}
  }
  // Le démon vérifie Host et Origin : on se présente comme le tableau de bord lui-même.
  return {
    '/api': {
      target: `${d.url}/api`,
      changeOrigin: true,
      headers: { authorization: `Bearer ${d.token}`, origin: d.url },
    },
  }
}
