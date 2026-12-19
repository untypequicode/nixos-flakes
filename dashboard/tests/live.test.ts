import { describe, expect, it } from 'vitest'
import { applyEvent, backoff, initialState, pruneJobs, replaceJobs, sortedJobs } from '~/utils/live'
import type { Job, StatusResponse } from '~/utils/types'

function job(id: string, state: Job['state'], extra: Partial<Job> = {}): Job {
  return {
    id, kind: 'check', label: 'Vérification des mises à jour', spec: { kind: 'check' }, repo: '/etc/nixos', repo_id: 'r1',
    state, origin: 'dashboard', created_at: Number(id.split('-')[0]), started_at: null, finished_at: null,
    progress: { phase: null, percent: null, detail: null, current: null }, cancellable: true, cancel_requested: false,
    summary: null, error: null, piste: null, result: null, log_lines: 0, ...extra,
  }
}

const status = (): StatusResponse => ({
  version: '0.1.0', config_path: '/c', config_error: null, system_repo: null, helper_target: null, helper_target_error: null,
  dashboard: { url: null, port: 7319, error: null, piste: null }, jobs: [], auto_upgrade: { installed: false, active: false, next_run: null },
  daemon: { state: 'unknown', updates: 0, message: null, checked_at: null, checking: false, upgrade: null },
})

describe('réducteur SSE', () => {
  it('met à jour l\'état global sur `status`', () => {
    const s = initialState()
    s.status = status()
    applyEvent(s, 'status', { state: 'updates', updates: 3, message: null, checked_at: 10, checking: false, upgrade: null })
    expect(s.status.daemon.updates).toBe(3)
  })

  it('suit les jobs actifs et signale la fin d\'un job', () => {
    const s = initialState()
    s.status = status()
    s.repos = [{ id: 'r1', path: '/etc/nixos', name: 'nixos', role: 'system', git: { is_repo: true, branch: 'main', dirty: [], lock_dirty: false }, updates: null, checked_at: null, error: null, job: null }]
    expect(applyEvent(s, 'job', job('100-1', 'running'))).toBeNull()
    expect(s.status.jobs.map(j => j.id)).toEqual(['100-1'])
    expect(s.repos[0]!.job).toBe('100-1')
    const eff = applyEvent(s, 'job', job('100-1', 'succeeded'))
    expect(eff).toEqual({ type: 'job-finished', job: expect.objectContaining({ id: '100-1' }) })
    expect(s.status.jobs).toEqual([])
    expect(s.repos[0]!.job).toBeNull()
  })

  it('incrémente les versions sur `repos` et `generations`', () => {
    const s = initialState()
    expect(applyEvent(s, 'repos', { ids: ['a', 'b'] })).toEqual({ type: 'refetch-repos' })
    expect(s.reposVersion).toBe(1)
    expect(s.repoVersions).toEqual({ a: 1, b: 1 })
    applyEvent(s, 'generations', {})
    expect(s.generationsVersion).toBe(1)
  })

  it('demande une relecture complète sur `resync` et relaie `log`', () => {
    const s = initialState()
    expect(applyEvent(s, 'resync', {})).toEqual({ type: 'refetch-all' })
    expect(applyEvent(s, 'log', { job: 'j', start: 4, lines: ['x'] })).toEqual({ type: 'log', event: { job: 'j', start: 4, lines: ['x'] } })
    expect(applyEvent(s, 'inconnu', {})).toBeNull()
  })

  it('garde les jobs actifs et les 100 terminés les plus récents', () => {
    const s = initialState()
    const jobs = Array.from({ length: 130 }, (_, i) => job(`${1000 + i}-${i}`, 'succeeded'))
    jobs.push(job('1-0', 'running'))
    replaceJobs(s, jobs)
    pruneJobs(s)
    expect(Object.keys(s.jobs)).toHaveLength(101)
    expect(s.jobs['1-0']).toBeDefined()
    expect(sortedJobs(s)[0]!.id).toBe('1129-129')
  })

  it('reconnexion : délai croissant plafonné', () => {
    expect([0, 1, 2, 3, 10].map(backoff)).toEqual([1000, 2000, 4000, 8000, 30000])
  })
})
