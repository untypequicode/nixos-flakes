import { describe, expect, it } from 'vitest'
import { LogRing } from '~/utils/logring'

describe('LogRing', () => {
  it('ajoute les tranches contiguës et ignore les doublons', () => {
    const r = new LogRing()
    r.reset(0, ['a', 'b'])
    expect(r.append(1, ['b', 'c'])).toBe('ok')
    expect(r.append(0, ['a'])).toBe('ok')
    expect(r.lines).toEqual(['a', 'b', 'c'])
    expect(r.next).toBe(3)
  })

  it('signale un trou sans rien ajouter, puis le comble', () => {
    const r = new LogRing()
    r.reset(0, ['a'])
    expect(r.append(5, ['f'])).toBe('gap')
    expect(r.lines).toEqual(['a'])
    r.fill(1, ['b', 'c', 'd', 'e', 'f'])
    expect(r.lines.join('')).toBe('abcdef')
  })

  it('marque les lignes perdues côté démon', () => {
    const r = new LogRing()
    r.reset(0, ['a'])
    r.fill(10, ['k'])
    expect(r.truncated).toBe(true)
    expect(r.first).toBe(10)
    expect(r.lines).toEqual(['k'])
    const s = new LogRing()
    s.reset(3, ['d'], 0)
    expect(s.truncated).toBe(true)
  })

  it('reste borné', () => {
    const r = new LogRing(3)
    r.reset(0, ['a', 'b'])
    r.append(2, ['c', 'd', 'e'])
    expect(r.lines).toEqual(['c', 'd', 'e'])
    expect(r.first).toBe(2)
    expect(r.next).toBe(5)
    expect(r.truncated).toBe(true)
    expect(r.text).toBe('c\nd\ne')
  })
})
