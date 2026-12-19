// Types JSON de l'API du démon (contrat : docs/ARCHITECTURE.md, « Types JSON »).

export type StateKind = 'unknown' | 'up_to_date' | 'updates' | 'error'
export type UpgradeOutcome = 'up_to_date' | 'applied' | 'rolled_back' | 'failed'

export interface UpgradeRecord {
  outcome: UpgradeOutcome
  finished_at: number
  message: string
}

export interface DaemonStatus {
  state: StateKind
  updates: number
  message: string | null
  checked_at: number | null
  checking: boolean
  upgrade: UpgradeRecord | null
}

export interface Change {
  name: string
  old_rev: string | null
  new_rev: string | null
  old_date: number | null
  new_date: number | null
}

export interface Git {
  is_repo: boolean
  branch: string | null
  dirty: string[]
  lock_dirty: boolean
}

export type Role = 'system' | 'tracked' | 'detected' | 'ignored'

export interface Repo {
  id: string
  path: string
  name: string
  role: Role
  git: Git
  updates: Change[] | null
  checked_at: number | null
  error: string | null
  job: string | null
}

export interface Input {
  name: string
  rev: string | null
  short_rev: string | null
  last_modified: number | null
  kind: string | null
  url: string | null
  follows: boolean
}

export interface SyncStatus {
  branch: string | null
  upstream: string | null
  ahead: number
  behind: number
  dirty: string[]
  summary: string
}

export interface RepoDetail extends Repo {
  inputs: Input[]
  inputs_error: string | null
  sync: SyncStatus | null
  sync_error: string | null
}

export interface Progress {
  phase: string | null
  percent: number | null
  detail: string | null
  current: string | null
}

export type JobState = 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled' | 'rolled_back'

export type JobKind =
  | 'check' | 'update' | 'commit' | 'push' | 'fetch' | 'sync' | 'apply' | 'upgrade'
  | 'rollback' | 'switch_to' | 'clean' | 'pkg_add' | 'pkg_remove' | 'pkg_move'

export type ApplyMode = 'switch' | 'boot' | 'test'

export type JobSpec =
  | { kind: 'check', repo?: string }
  | { kind: 'update', repo?: string, inputs?: string[], commit?: boolean }
  | { kind: 'commit', repo?: string, message?: string, all?: boolean }
  | { kind: 'push' | 'fetch' | 'sync', repo?: string }
  | { kind: 'apply', mode?: ApplyMode }
  | { kind: 'upgrade' | 'rollback' }
  | { kind: 'switch_to', generation: number }
  | { kind: 'clean', keep?: number, older_than_days?: number }
  | { kind: 'pkg_add' | 'pkg_remove', repo?: string, name: string, file: string, location: string }
  | { kind: 'pkg_move', repo?: string, name: string, from_file: string, from_location: string, to_file: string, to_location: string }

export interface Job {
  id: string
  kind: JobKind
  label: string
  spec: JobSpec
  repo: string | null
  repo_id: string | null
  state: JobState
  origin: 'dashboard' | 'cli' | 'tray'
  created_at: number
  started_at: number | null
  finished_at: number | null
  progress: Progress
  cancellable: boolean
  cancel_requested: boolean
  summary: string | null
  error: string | null
  piste: string | null
  result: Record<string, unknown> | null
  log_lines: number
}

export interface Generation {
  number: number
  path: string
  date: number
  nixos_version: string | null
  kernel_version: string | null
  current: boolean
  booted: boolean
}

export interface ClosureChange {
  name: string
  old_versions: string[]
  new_versions: string[]
  size_delta_bytes: number | null
  kind: 'added' | 'removed' | 'changed' | 'size'
}

export interface TimerInfo {
  installed: boolean
  active: boolean
  next_run: number | null
}

export interface StatusResponse {
  version: string
  daemon: DaemonStatus
  config_path: string
  config_error: string | null
  system_repo: { id: string, path: string, source: 'user' | 'env' | 'system-default' | 'legacy', attr: string | null } | null
  helper_target: { repo: string, attr: string } | null
  helper_target_error: string | null
  dashboard: { url: string | null, port: number, error: string | null, piste: string | null }
  jobs: Job[]
  auto_upgrade: TimerInfo
}

export interface JobLog {
  start: number
  next: number
  lines: string[]
}

export interface PackageLocation {
  id: string
  attr_path: string
  scope: string | null
  read_only: string | null
  packages: { name: string, simple: boolean }[]
}

export interface PackagesResponse {
  repo: string
  path: string
  files: { file: string, locations: PackageLocation[] }[]
}

export interface SearchResult {
  attr: string
  name: string
  version: string
  description: string
  license: string | null
  from_cache: boolean
}

export interface TokenInfo {
  present: boolean
  source: 'file' | 'dashboard' | 'system' | 'none'
  path: string | null
  readable: boolean | null
  editable: boolean
}

export interface Settings {
  config_path: string
  scan_roots: string[]
  scan_depth: number
  check_interval_minutes: number
  dashboard_port: {
    configured: number | null
    system_default: number | null
    effective: number
    source: 'user' | 'system_default' | 'default'
    listening: number | null
    restart_needed: boolean
  }
  browser_command: string | null
  github_token: TokenInfo
}
