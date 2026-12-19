// Résumé d'un échec : extrait les lignes clés d'un journal nix/git et reconnaît les causes
// fréquentes pour les expliquer en français avec une correction concrète.

export interface FailureSummary {
  /** Phrase courte : ce qui s'est passé. */
  title: string
  /** Explication et marche à suivre. */
  explanation: string | null
  /** Lignes clés du journal (sans le bruit). */
  lines: string[]
  /** Extrait de configuration à ajouter, le cas échéant. */
  fix: { label: string, code: string } | null
  /** Lien interne utile (Réglages, Générations…). */
  link: { label: string, to: string } | null
}

// eslint-disable-next-line no-control-regex
const ANSI = /\x1B\[[0-9;?]*[A-Za-z]/g
const STORE_SRC = /\/nix\/store\/[a-z0-9]{32}-source\//g

export function cleanLine(l: string): string {
  return l.replace(ANSI, '').replace(STORE_SRC, '').replace(/\s+$/, '')
}

/** Lignes clés : chaque bloc `error:` et sa suite immédiate (bornée), sans doublon. */
export function keyLines(lines: string[], max = 14): string[] {
  const out: string[] = []
  const seen = new Set<string>()
  const clean = lines.map(cleanLine)
  for (let i = 0; i < clean.length && out.length < max; i++) {
    const l = clean[i]!
    if (!/^\s*(error|erreur)\s*:/i.test(l) && !/^\s*(Failed assertions|warning: .*refusing)/.test(l)) continue
    if (seen.has(l.trim())) continue
    for (let j = i; j < clean.length && j < i + 6 && out.length < max; j++) {
      const t = clean[j]!.trim()
      if (j > i && (t === '' || /^(error|erreur)\s*:/i.test(t))) break
      if (t.startsWith('… ') || t.startsWith('at «')) continue
      if (t && !seen.has(t)) {
        seen.add(t)
        out.push(t)
      }
    }
  }
  return out
}

const q = '[‘\'"`«]\\s?'
const qe = '\\s?[’\'"`»]'

interface Rule {
  test: RegExp
  build: (m: RegExpMatchArray, all: string) => Omit<FailureSummary, 'lines'>
}

const RULES: Rule[] = [
  {
    test: new RegExp(`Package ${q}([^’'"\`»]+)${qe}.*?is marked as insecure`),
    build: m => ({
      title: `Paquet non sûr refusé : ${m[1]}`,
      explanation: 'nixpkgs signale des failles connues dans ce paquet et refuse de l\'évaluer. Remplacez-le si possible ; sinon autorisez explicitement cette version dans la configuration du dépôt système, puis relancez l\'application.',
      fix: { label: 'À ajouter à la configuration NixOS', code: `nixpkgs.config.permittedInsecurePackages = [\n  "${m[1]}"\n];` },
      link: null,
    }),
  },
  {
    test: new RegExp(`Package ${q}([^’'"\`»]+)${qe}.*?has an unfree license`),
    build: m => ({
      title: `Licence non libre refusée : ${m[1]}`,
      explanation: 'Ce paquet n\'est pas sous licence libre et nixpkgs ne l\'évalue pas sans accord explicite.',
      fix: { label: 'À ajouter à la configuration NixOS', code: 'nixpkgs.config.allowUnfree = true;' },
      link: null,
    }),
  },
  {
    test: new RegExp(`Package ${q}([^’'"\`»]+)${qe}.*?is marked as broken`),
    build: m => ({
      title: `Paquet cassé : ${m[1]}`,
      explanation: 'nixpkgs marque ce paquet comme cassé dans cette révision. Retirez-le, attendez un correctif en amont, ou revenez à la révision précédente de nixpkgs (mise à jour sélective des inputs).',
      fix: null,
      link: null,
    }),
  },
  {
    test: /is not available on the requested hostPlatform/,
    build: () => ({
      title: 'Paquet indisponible pour cette architecture',
      explanation: 'Un paquet déclaré ne prend pas en charge le système de la machine. Retirez-le de la configuration.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /hash mismatch in fixed-output derivation/,
    build: (_m, all) => {
      const got = /got:\s*(\S+)/.exec(all)?.[1]
      return {
        title: 'Empreinte incorrecte d\'une source téléchargée',
        explanation: got
          ? `Remplacez l'empreinte déclarée par celle obtenue : ${got}`
          : 'L\'empreinte déclarée ne correspond pas à la source téléchargée : mettez-la à jour.',
        fix: null,
        link: null,
      }
    },
  },
  {
    test: /The option [`‘']([^`’']+)['’`] does not exist/,
    build: m => ({
      title: `Option inconnue : ${m[1]}`,
      explanation: 'Cette option n\'existe pas (ou plus) dans cette version de NixOS. Vérifiez son nom ou les notes de version.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /Failed assertions:/,
    build: () => ({
      title: 'Assertion de la configuration en échec',
      explanation: 'La configuration NixOS refuse un réglage incohérent : le message ci-dessous indique lequel.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /(undefined variable|attribute) [`‘']([^`’']+)['’`]( missing)?/,
    build: m => ({
      title: m[1] === 'undefined variable' ? `Variable inconnue : ${m[2]}` : `Attribut manquant : ${m[2]}`,
      explanation: 'Erreur d\'évaluation dans un fichier de config : la ligne « at » ci-dessous donne le fichier et la position.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /syntax error/,
    build: () => ({
      title: 'Erreur de syntaxe Nix',
      explanation: 'Un fichier de config ne se lit pas : corrigez-le à la position indiquée.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /API rate limit exceeded|HTTP error 403.*github|rate limit/i,
    build: () => ({
      title: 'Limite de requêtes GitHub atteinte',
      explanation: 'Sans jeton GitHub, GitHub limite le nombre de requêtes anonymes. Enregistrez un jeton GitHub dans les réglages.',
      fix: null,
      link: { label: 'Ouvrir les réglages', to: '/reglages#jeton' },
    }),
  },
  {
    test: /No space left on device/,
    build: () => ({
      title: 'Disque plein',
      explanation: 'Le store Nix manque de place. Un nettoyage des anciennes générations libère de l\'espace.',
      fix: null,
      link: { label: 'Nettoyer les générations', to: '/generations?nettoyage=1' },
    }),
  },
  {
    test: /Could not resolve host|unable to download|cannot connect to|Connection timed out|Network is unreachable/i,
    build: () => ({
      title: 'Réseau injoignable',
      explanation: 'Une source n\'a pas pu être téléchargée. Vérifiez la connexion puis relancez.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /autorisation refusée|Not authorized|Request dismissed|Error executing command as another user/i,
    build: () => ({
      title: 'Autorisation refusée',
      explanation: 'La demande de droits système a été refusée ou fermée : rien n\'a été modifié.',
      fix: null,
      link: null,
    }),
  },
  {
    test: /builder for [‘'"]?\/nix\/store\/[a-z0-9]{32}-([^'’"]+?)\.drv[’'"]? failed/,
    build: m => ({
      title: `La construction de ${m[1]} a échoué`,
      explanation: 'Les dernières lignes de la construction ci-dessous en donnent la cause. Le journal complet est téléchargeable.',
      fix: null,
      link: null,
    }),
  },
]

/** Résumé d'un job en échec (journal, `error` et `piste` du job). */
export function summarizeFailure(log: string[], error: string | null, piste: string | null): FailureSummary {
  const all = [...log, error ?? ''].map(cleanLine).join('\n')
  const lines = keyLines(log)
  for (const r of RULES) {
    const m = all.match(r.test)
    if (m) return { ...r.build(m, all), lines }
  }
  return {
    title: error ? firstLine(error) : 'L\'opération a échoué',
    explanation: piste,
    lines,
    fix: null,
    link: null,
  }
}

function firstLine(s: string): string {
  const l = s.split('\n').find(x => x.trim()) ?? s
  return l.length > 180 ? `${l.slice(0, 177)}…` : l
}
