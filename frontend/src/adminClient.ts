import { api, type RootInfo } from './types'

export interface RootConfig extends RootInfo {
  name: string
  recursive: boolean
  enabled: boolean
  ignores: string[]
  lastScanAt: number | null
  lastJobId: string | null
  status: string
  assetCount: number
}

export interface ScanJob {
  id: string
  rootId: string
  rootName: string
  status: 'queued' | 'running' | 'completed' | 'failed' | 'cancelled'
  scanned: number
  added: number
  updated: number
  skipped: number
  missing: number
  errors: string[]
  startedAt: number
  finishedAt: number | null
}

export interface TagInfo {
  name: string
  count: number
  collection_count: number
  color: string
  description: string
  aliases: string[]
}

export interface Settings {
  database_path: string
  cache_path: string
  cache_size_bytes: number
  cache_limit_mb: number
  watch_enabled: boolean
  mcp_command: string
  mcp_args: string[]
  mcp_env: Record<string, string>
}

export function adminApi<T>(path: string, method = 'GET', data?: unknown, signal?: AbortSignal): Promise<T> {
  return api<T>('/api/' + path, { method, signal, body: data === undefined ? undefined : JSON.stringify(data) })
}
export function dateLabel(seconds: number | null) {
  return seconds ? new Intl.DateTimeFormat('zh-CN', { dateStyle: 'short', timeStyle: 'short', hour12: false }).format(new Date(seconds * 1000)) : '—'
}

export function errorText(error: unknown) {
  return error instanceof Error ? error.message : String(error)
}
