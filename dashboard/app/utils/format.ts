// Mise en forme (français) : dates, durées, tailles, révisions, progression.

const dateFmt = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', year: 'numeric' })
const dateTimeFmt = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
const fullFmt = new Intl.DateTimeFormat('fr-FR', { dateStyle: 'full', timeStyle: 'medium' })
const timeFmt = new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' })

export function formatDate(ts: number | null | undefined): string {
  return ts ? dateFmt.format(ts * 1000) : '—'
}

export function formatDateTime(ts: number | null | undefined): string {
  return ts ? dateTimeFmt.format(ts * 1000) : '—'
}

/** Date complète, pour les infobulles (`title`). */
export function formatFull(ts: number | null | undefined): string {
  return ts ? fullFmt.format(ts * 1000) : ''
}

/** « il y a 12 min », « dans 3 h », « hier »… `now` en secondes. */
export function relativeTime(ts: number | null | undefined, now: number = Date.now() / 1000): string {
  if (!ts) return 'jamais'
  const d = ts - now
  const a = Math.abs(d)
  const future = d > 0
  const wrap = (s: string) => (future ? `dans ${s}` : `il y a ${s}`)
  if (a < 45) return future ? 'dans un instant' : 'à l\'instant'
  if (a < 3600) return wrap(`${Math.max(1, Math.round(a / 60))} min`)
  if (a < 86400) return wrap(`${Math.round(a / 3600)} h`)
  const days = Math.round(a / 86400)
  if (days === 1) return future ? `demain à ${timeFmt.format(ts * 1000)}` : `hier à ${timeFmt.format(ts * 1000)}`
  if (days < 30) return wrap(`${days} j`)
  return formatDate(ts)
}

/** Durée en secondes → « 42 s », « 3 min 05 s », « 1 h 02 min ». */
export function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds))
  if (s < 60) return `${s} s`
  const m = Math.floor(s / 60)
  if (m < 60) return `${m} min ${String(s % 60).padStart(2, '0')} s`
  const h = Math.floor(m / 60)
  return `${h} h ${String(m % 60).padStart(2, '0')} min`
}

const UNITS = ['o', 'Kio', 'Mio', 'Gio', 'Tio']

/** Taille en octets (unités binaires, virgule française). */
export function formatBytes(bytes: number): string {
  let v = Math.abs(bytes)
  let u = 0
  while (v >= 1024 && u < UNITS.length - 1) {
    v /= 1024
    u++
  }
  const n = u === 0 ? String(v) : v.toLocaleString('fr-FR', { maximumFractionDigits: v < 10 ? 1 : 0 })
  return `${n} ${UNITS[u]}`
}

/** Variation de taille signée : « +1,2 Mio », « −340 Kio », « 0 o ». */
export function formatDelta(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined) return ''
  if (bytes === 0) return '0 o'
  return `${bytes > 0 ? '+' : '−'}${formatBytes(bytes)}`
}

/** Révision courte (7 caractères). */
export function shortRev(rev: string | null | undefined): string {
  if (!rev) return '—'
  return rev.length > 7 ? rev.slice(0, 7) : rev
}

/** Pourcentage borné et arrondi, ou null. */
export function clampPercent(p: number | null | undefined): number | null {
  if (p === null || p === undefined || Number.isNaN(p)) return null
  return Math.min(100, Math.max(0, Math.round(p)))
}

/** Ligne de progression d'un job : « Construction · 42 % · 3/4 constructions ». */
export function progressLine(p: { phase: string | null, percent: number | null, detail: string | null }): string {
  const parts: string[] = []
  if (p.phase) parts.push(p.phase)
  const pc = clampPercent(p.percent)
  if (pc !== null) parts.push(`${pc} %`)
  if (p.detail) parts.push(p.detail)
  return parts.join(' · ')
}

/** Accord simple : `plural(3, 'mise à jour', 'mises à jour')` → « 3 mises à jour ». */
export function plural(n: number, one: string, many: string): string {
  return `${n.toLocaleString('fr-FR')} ${n > 1 ? many : one}`
}

/** Raccourcit un chemin du dossier personnel en `~/…` pour l'affichage. */
export function tildify(path: string, home?: string | null): string {
  if (home && (path === home || path.startsWith(`${home}/`))) return `~${path.slice(home.length)}`
  const m = /^\/home\/[^/]+/.exec(path)
  return m ? `~${path.slice(m[0].length)}` : path
}

/** Nom du store sans hachage : `/nix/store/abc…-nixos-system-x` → `nixos-system-x`. */
export function storeName(path: string): string {
  const base = path.split('/').pop() ?? path
  return base.replace(/^[a-z0-9]{32}-/, '')
}

/**
 * Libellé court d'un paquet déclaré. Un paquet simple (`ripgrep`) est rendu tel quel ; une
 * expression (`(pkgs.writeShellApplication { name = "x"; … })`) est résumée par le nom qu'elle
 * déclare, sinon par son début sur une ligne, pour ne pas déborder de sa pastille.
 */
export function packageLabel(text: string, max = 40): string {
  const flat = text.replace(/\s+/g, ' ').trim()
  if (!/[\s({]/.test(flat)) return flat
  const name = /\bname\s*=\s*"([^"]+)"/.exec(flat)?.[1]
  const fn = /^\(?\s*(?:pkgs\.)?([\w.-]+)/.exec(flat)?.[1]
  if (name) return fn && fn !== name ? `${name} (${fn})` : name
  return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat
}
