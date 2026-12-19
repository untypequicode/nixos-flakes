import { describe, expect, it } from 'vitest'
import { cleanLine, keyLines, summarizeFailure } from '~/utils/failure'

const insecure = `building the system configuration...
error:
       … while calling the 'throw' builtin
         at /nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-source/pkgs/stdenv/generic/check-meta.nix:12:5:
       error: Package ‘olm-3.2.16’ in /nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-source/pkgs/by-name/ol/olm/package.nix:37 is marked as insecure, refusing to evaluate.

       Known issues:
        - The libolm end‐to‐end encryption library is deprecated`.split('\n')

describe('résumé d\'échec', () => {
  it('reconnaît un paquet non sûr et propose permittedInsecurePackages', () => {
    const s = summarizeFailure(insecure, 'la construction a échoué', null)
    expect(s.title).toContain('olm-3.2.16')
    expect(s.fix?.code).toBe('nixpkgs.config.permittedInsecurePackages = [\n  "olm-3.2.16"\n];')
    expect(s.lines.some(l => l.includes('is marked as insecure'))).toBe(true)
    // chemins du store raccourcis
    expect(s.lines.join('\n')).not.toContain('/nix/store/aaaa')
  })

  it('reconnaît une licence non libre', () => {
    const s = summarizeFailure(['error: Package ‘vscode-1.95’ in /x is has an unfree license (‘unfree’), refusing to evaluate.'.replace('is has', 'has')], null, null)
    expect(s.fix?.code).toBe('nixpkgs.config.allowUnfree = true;')
  })

  it('reconnaît une empreinte incorrecte et donne la bonne', () => {
    const log = ['error: hash mismatch in fixed-output derivation \'/nix/store/x.drv\':', '         specified: sha256-AAA=', '            got:    sha256-BBB=']
    const s = summarizeFailure(log, null, null)
    expect(s.explanation).toContain('sha256-BBB=')
  })

  it('renvoie vers les réglages pour la limite GitHub', () => {
    const s = summarizeFailure(['error: unable to download: HTTP error 403 (API rate limit exceeded)'], null, null)
    expect(s.link?.to).toBe('/reglages#jeton')
  })

  it('nomme la dérivation dont la construction échoue', () => {
    const s = summarizeFailure(['error: builder for \'/nix/store/abcdefghijklmnopqrstuvwxyz012345-hello-2.12.drv\' failed with exit code 2'], null, null)
    expect(s.title).toBe('La construction de hello-2.12 a échoué')
  })

  it('retombe sur l\'erreur et la piste du job', () => {
    const s = summarizeFailure(['rien d\'utile'], 'arbre sale : commitez d\'abord\ndétails', 'git status')
    expect(s.title).toBe('arbre sale : commitez d\'abord')
    expect(s.explanation).toBe('git status')
    expect(s.fix).toBeNull()
  })

  it('extrait les lignes clés sans doublon ni séquences ANSI', () => {
    expect(cleanLine('\u001B[31;1merror:\u001B[0m boom')).toBe('error: boom')
    const lines = keyLines(['ok', 'error: a', '  détail', '', 'error: a', 'fin'])
    expect(lines).toEqual(['error: a', 'détail'])
  })
})
