import { describe, expect, it } from 'vitest'
import { clampPercent, formatBytes, formatDelta, formatDuration, packageLabel, plural, progressLine, relativeTime, shortRev, storeName, tildify } from '~/utils/format'
import { parseErrorBody } from '~/utils/api'
import { lockCommitMessage, syncRefusal } from '~/utils/commit'
import { deletable, totalDelta, versions } from '~/utils/generations'
import type { Generation } from '~/utils/types'

const nb = (s: string) => s.replace(/[  ]/g, ' ')

describe('mise en forme', () => {
  it('progression', () => {
    expect(progressLine({ phase: 'Construction', percent: 41.6, detail: '3/4 constructions' })).toBe('Construction · 42 % · 3/4 constructions')
    expect(progressLine({ phase: null, percent: null, detail: null })).toBe('')
    expect(clampPercent(140)).toBe(100)
    expect(clampPercent(Number.NaN)).toBeNull()
  })

  it('durées et dates relatives', () => {
    expect(formatDuration(42)).toBe('42 s')
    expect(formatDuration(185)).toBe('3 min 05 s')
    expect(formatDuration(3720)).toBe('1 h 02 min')
    const now = 1_000_000
    expect(relativeTime(null, now)).toBe('jamais')
    expect(relativeTime(now - 10, now)).toBe('à l\'instant')
    expect(relativeTime(now - 720, now)).toBe('il y a 12 min')
    expect(relativeTime(now + 3 * 3600, now)).toBe('dans 3 h')
    expect(relativeTime(now - 5 * 86400, now)).toBe('il y a 5 j')
  })

  it('tailles binaires signées', () => {
    expect(formatBytes(512)).toBe('512 o')
    expect(nb(formatBytes(1536))).toBe('1,5 Kio')
    expect(nb(formatDelta(-3 * 1024 * 1024))).toBe('−3 Mio')
    expect(nb(formatDelta(1258291))).toBe('+1,2 Mio')
    expect(formatDelta(0)).toBe('0 o')
    expect(formatDelta(null)).toBe('')
  })

  it('divers', () => {
    expect(shortRev('0123456789abcdef')).toBe('0123456')
    expect(shortRev(null)).toBe('—')
    expect(nb(plural(1, 'mise à jour', 'mises à jour'))).toBe('1 mise à jour')
    expect(nb(plural(1200, 'ligne', 'lignes'))).toBe('1 200 lignes')
    expect(tildify('/home/alice/nixos')).toBe('~/nixos')
    expect(tildify('/etc/nixos')).toBe('/etc/nixos')
    expect(storeName('/nix/store/abcdefghijklmnopqrstuvwxyz012345-hello-2.12')).toBe('hello-2.12')
  })

  it('erreurs de l\'API', () => {
    expect(parseErrorBody(409, '{"error":"dépôt occupé","piste":"attendez"}')).toEqual({ message: 'dépôt occupé', piste: 'attendez' })
    expect(parseErrorBody(422, 'Failed to deserialize the JSON body')).toEqual({ message: 'Failed to deserialize the JSON body', piste: null })
    expect(parseErrorBody(502, '<html>bad gateway</html>').message).toBe('le démon a répondu 502')
  })
})

describe('git', () => {
  it('message de commit identique au cœur', () => {
    expect(lockCommitMessage([])).toBe('flake.lock: update inputs')
    expect(lockCommitMessage([
      { name: 'nixpkgs', old_rev: 'aaaaaaaaaa', new_rev: 'bbbbbbbbbb', old_date: 1, new_date: 2 },
      { name: 'new', old_rev: null, new_rev: 'ccccccccc', old_date: null, new_date: 2 },
      { name: 'old', old_rev: 'ddddddddd', new_rev: null, old_date: 1, new_date: null },
    ])).toBe('flake.lock: update inputs\n\n- nixpkgs: aaaaaaa -> bbbbbbb\n- new: added ccccccc\n- old: removed (was ddddddd)')
  })

  it('raisons de refus de la synchronisation', () => {
    expect(syncRefusal({ upstream: null, ahead: 0, behind: 1, dirty: [] })).toContain('amont')
    expect(syncRefusal({ upstream: 'origin/main', ahead: 0, behind: 1, dirty: ['a.nix'] })).toContain('non commitées')
    expect(syncRefusal({ upstream: 'origin/main', ahead: 1, behind: 1, dirty: [] })).toContain('divergé')
    expect(syncRefusal({ upstream: 'origin/main', ahead: 0, behind: 2, dirty: [] })).toBeNull()
  })
})

describe('générations', () => {
  const g = (number: number, date: number, current = false, booted = false): Generation =>
    ({ number, date, current, booted, path: '', nixos_version: null, kernel_version: null })
  const gens = [g(1, 0), g(2, 100), g(3, 200, false, true), g(4, 300), g(5, 400, true)]

  it('ne supprime jamais l\'active ni celle du démarrage', () => {
    expect(deletable(gens, { keep: 1 }, 1000)).toEqual([1, 2])
    expect(deletable(gens, { keep: 0 }, 1000)).toEqual([1, 2, 4])
    expect(deletable(gens, { keep: 10 }, 1000)).toEqual([])
    expect(deletable(gens, { older_than_days: 1 }, 86_400 + 150)).toEqual([1, 2])
  })

  it('totaux et versions', () => {
    expect(totalDelta([{ name: 'a', old_versions: [], new_versions: ['1'], size_delta_bytes: 10, kind: 'added' }, { name: 'b', old_versions: [''], new_versions: [''], size_delta_bytes: null, kind: 'size' }])).toBe(10)
    expect(versions([])).toBe('∅')
    expect(versions(['', '2.0'])).toBe('ε, 2.0')
  })
})

describe('packageLabel', () => {
  it('garde un paquet simple', () => {
    expect(packageLabel('ripgrep')).toBe('ripgrep')
    expect(packageLabel('python3Packages.requests')).toBe('python3Packages.requests')
  })
  it('résume une expression par le nom déclaré', () => {
    const e = `(pkgs.writeShellApplication {\n  name = "caffeine-toggle";\n  runtimeInputs = [ pkgs.libnotify ];\n  text = ''…'';\n})`
    expect(packageLabel(e)).toBe('caffeine-toggle (writeShellApplication)')
  })
  it('tronque une expression sans nom', () => {
    const l = packageLabel('(callPackage ./pkgs/un-paquet-local-au-nom-tres-long { inherit foo bar; })')
    expect(l.length).toBeLessThanOrEqual(40)
    expect(l.endsWith('…')).toBe(true)
  })
})
