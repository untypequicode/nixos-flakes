// Journal d'un job côté client : lignes numérotées, bornées, sans doublon ni trou silencieux.
// Le démon numérote chaque ligne (à partir de 0) ; `GET /api/jobs/{id}?since=N` et les
// événements SSE `log` donnent des tranches `{start, lines}`.

export type AppendResult = 'ok' | 'gap'

export class LogRing {
  readonly cap: number
  /** Lignes gardées (les plus récentes). */
  lines: string[] = []
  /** Numéro de `lines[0]`. */
  first = 0
  /** Numéro de la prochaine ligne attendue. */
  next = 0
  /** Des lignes ont été perdues (côté démon ou par la borne locale). */
  truncated = false

  constructor(cap = 5000) {
    this.cap = cap
  }

  /** Remplace tout par une tranche (réponse de `GET /api/jobs/{id}?since=…`). */
  reset(start: number, lines: string[], since = 0): void {
    this.lines = lines.slice()
    this.first = start
    this.next = start + lines.length
    this.truncated = start > since
    this.trim()
  }

  /**
   * Ajoute une tranche. Les lignes déjà connues sont ignorées ; une tranche qui commence
   * après `next` laisse un trou : renvoie `gap` (relire avec `?since=next`) sans rien ajouter.
   */
  append(start: number, lines: string[]): AppendResult {
    if (start > this.next) return 'gap'
    const skip = this.next - start
    if (skip >= lines.length) return 'ok'
    const fresh = skip > 0 ? lines.slice(skip) : lines
    for (const l of fresh) this.lines.push(l)
    this.next += fresh.length
    this.trim()
    return 'ok'
  }

  /** Comble un trou : tranche relue après `gap` (peut commencer après `next` si perdue). */
  fill(start: number, lines: string[]): void {
    if (start > this.next) {
      this.truncated = true
      this.lines = []
      this.first = start
      this.next = start
    }
    this.append(start, lines)
  }

  private trim(): void {
    const extra = this.lines.length - this.cap
    if (extra > 0) {
      this.lines.splice(0, extra)
      this.first += extra
      this.truncated = true
    }
  }

  get text(): string {
    return this.lines.join('\n')
  }
}
