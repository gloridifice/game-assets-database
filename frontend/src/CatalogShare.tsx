import { useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Button } from '@astryxdesign/core/Button'
import { Archive, Download, Upload } from 'lucide-react'
import { AdminDialog } from './ImportPanel'
import { adminApi, dateLabel, errorText } from './adminClient'
import { formatBytes } from './types'

const statusLabels = {
  queued_export: '等待导出', exporting: '正在打包', uploading: '等待上传',
  queued_validation: '等待校验', validating: '正在校验', awaiting_confirmation: '待确认',
  queued_import: '等待入库', importing: '正在入库', succeeded: '已完成',
  already_imported: '已导入', expired: '已过期', failed: '失败',
} as const
const countLabels = {
  collections: '合集', assets: '资产', tags: '标签', aliases: '别名',
  covers: '封面', files: '原件', memberships: '合集成员关系', relationships: '资产关系',
} as const
const queryKey = ['catalog-share-jobs']
const chunkSize = 8 * 1024 * 1024

type Counts = Record<keyof typeof countLabels, number>
type Rename = { from: string; to: string }
type Preview = {
  counts: Counts
  collection_renames: Rename[]
  tags: (Rename & { reuse: boolean; aliases: Rename[] })[]
  license_adjustments: number
}
type Job = {
  id: string; kind: 'export' | 'import'; status: keyof typeof statusLabels
  filename: string; size: number | null; offset: number; done: number; total: number | null
  unit: 'bytes' | 'files' | null; created_at: number; expires_at: number | null
  preview: Preview | null; preview_revision: string | null
  result: { counts?: Counts; download_path?: string } | null
  error: { code: string; message: string } | null
}

function rememberFile(job: Job, file: File) {
  try { localStorage.setItem(`share-file:${job.id}`, String(file.lastModified)) } catch { /* Optional metadata. */ }
}
function matchesFile(job: Job, file: File) {
  if (file.name !== job.filename || file.size !== job.size) return false
  try {
    const modified = localStorage.getItem(`share-file:${job.id}`)
    return modified === null || Number(modified) === file.lastModified
  } catch { return true }
}

async function sendZip(job: Job, file: File, signal: AbortSignal, progress: (offset: number) => void) {
  let offset = job.offset
  progress(offset)
  while (offset < file.size) {
    const end = Math.min(file.size, offset + chunkSize)
    const response = await fetch(`/api/share/jobs/${job.id}/upload`, {
      method: 'PUT', signal,
      headers: { 'Content-Type': 'application/octet-stream', 'Upload-Offset': String(offset) },
      body: file.slice(offset, end),
    })
    if (!response.ok) {
      const failure = await response.json().catch(() => null)
      throw new Error(failure?.error || `上传中断（${response.status}）。请选择同一个 ZIP 继续。`)
    }
    const saved = Number(response.headers.get('Upload-Offset'))
    if (saved !== end) throw new Error('服务端上传偏移发生变化，请重新选择 ZIP 继续。')
    offset = saved
    progress(offset)
  }
  try { localStorage.removeItem(`share-file:${job.id}`) } catch { /* Optional metadata. */ }
}

export function CatalogShare({ onImported }: { onImported: () => void }) {
  const client = useQueryClient()
  const fileInput = useRef<HTMLInputElement>(null)
  const target = useRef<Job | undefined>(undefined)
  const controller = useRef<AbortController | null>(null)
  const seen = useRef(new Set<string>())
  const [upload, setUpload] = useState<{ id: string; offset: number }>()
  const [review, setReview] = useState<Job>()
  const [busy, setBusy] = useState(false)
  const [sending, setSending] = useState(false)
  const [failure, setFailure] = useState('')
  const jobs = useQuery({
    queryKey,
    queryFn: ({ signal }) => adminApi<Job[]>('share/jobs', 'GET', undefined, signal),
    refetchInterval: 1500,
  })
  const reload = () => client.invalidateQueries({ queryKey })
  useEffect(() => () => controller.current?.abort(), [])
  useEffect(() => {
    let changed = false
    for (const job of jobs.data ?? []) {
      if (job.kind !== 'import' || job.status !== 'succeeded' || seen.current.has(job.id)) continue
      seen.current.add(job.id)
      changed = true
    }
    if (changed) onImported()
  }, [jobs.data, onImported])

  function pick(job?: Job) {
    target.current = job
    fileInput.current?.click()
  }
  async function uploadFile(file: File, resume?: Job) {
    if (sending) return
    const transfer = new AbortController()
    controller.current = transfer
    setSending(true)
    setFailure('')
    try {
      const job = resume
        ? await adminApi<Job>(`share/jobs/${resume.id}`, 'GET', undefined, transfer.signal)
        : await adminApi<Job>('share/imports', 'POST', { filename: file.name, size: file.size }, transfer.signal)
      if (job.status !== 'uploading') throw new Error('该任务已不再接收上传，请查看任务状态。')
      if (!matchesFile(job, file)) throw new Error('请选择此任务最初上传的 ZIP 文件。')
      rememberFile(job, file)
      void reload()
      await sendZip(job, file, transfer.signal, offset => setUpload({ id: job.id, offset }))
    } catch (e) {
      if (!transfer.signal.aborted) setFailure(errorText(e))
    } finally {
      if (!transfer.signal.aborted) {
        setSending(false)
        setUpload(undefined)
        void reload()
      }
      if (controller.current === transfer) controller.current = null
    }
  }
  async function enqueue(path: string, input: unknown = {}) {
    setBusy(true)
    setFailure('')
    try {
      await adminApi<Job>(path, 'POST', input)
      setReview(undefined)
    } catch (e) {
      setReview(undefined)
      setFailure(errorText(e))
    } finally {
      setBusy(false)
      void reload()
    }
  }
  const reviewLive = review && jobs.data?.find(job => job.id === review.id)
  const previewChanged = reviewLive && (reviewLive.status !== 'awaiting_confirmation' || reviewLive.preview_revision !== review?.preview_revision)

  return <section className="ad-block" aria-labelledby="catalog-share-heading">
    <header className="ad-blockhead">
      <h2 id="catalog-share-heading"><Archive size={18} aria-hidden="true"/>整库分享</h2>
      <nav className="ad-inline share-actions" aria-label="整库分享操作">
        <Button label="导出 ZIP" size="sm" icon={<Download size={16}/>} isDisabled={busy} onClick={() => void enqueue('share/exports')}/>
        <Button label="导入 ZIP" size="sm" variant="primary" icon={<Upload size={16}/>} isDisabled={sending} onClick={() => pick()}/>
      </nav>
    </header>
    <p className="share-inset">分享正常合集、资产及原件，不含回收站和本机设置。导入会创建副本，先校验，再确认入库。</p>
    <input ref={fileInput} type="file" hidden accept=".zip,application/zip" aria-label="选择整库分享 ZIP" onChange={event => {
      const file = event.currentTarget.files?.[0]
      event.currentTarget.value = ''
      if (file) void uploadFile(file, target.current)
    }}/>
    {(failure || jobs.error) && <p className="ad-error" role="alert">{failure || errorText(jobs.error)}</p>}
    {jobs.isPending && <p className="share-inset" role="status">正在加载分享任务…</p>}
    {jobs.data?.length === 0 && <p className="share-inset">暂无分享任务。刷新或关闭页面不会中止已上传完成的任务。</p>}
    {!!jobs.data?.length && <ul className="share-jobs" aria-label="分享任务">
      {jobs.data.map(job => {
        const offset = upload?.id === job.id ? upload.offset : job.offset
        const advancing = ['exporting', 'validating', 'importing'].includes(job.status)
        return <li key={job.id} className="share-job">
          <section aria-label={job.filename} className="share-job-info">
            <strong>{job.filename}</strong>
            <p>{job.kind === 'import' ? '导入' : '导出'} · {statusLabels[job.status]} · {dateLabel(job.created_at)}</p>
            {job.status === 'uploading' && job.size !== null && <p>{formatBytes(offset)} / {formatBytes(job.size)}</p>}
            {advancing && job.unit === 'files' && job.total !== null && <p>{job.done} / {job.total} 个文件</p>}
            {job.expires_at !== null && job.status !== 'expired' && <p>有效至 {dateLabel(job.expires_at)}</p>}
            {job.result?.counts && <p>{job.result.counts.collections} 个合集 · {job.result.counts.assets} 个资产</p>}
            {job.error && <p role="status">{job.error.message}</p>}
          </section>
          {job.status === 'uploading' && <Button label="继续上传" size="sm" isDisabled={sending} onClick={() => pick(job)}/>}
          {job.status === 'awaiting_confirmation' && <Button label="查看导入预览" size="sm" onClick={() => setReview(job)}/>}
          {job.status === 'succeeded' && job.result?.download_path && <Button label="下载 ZIP" size="sm" href={job.result.download_path} download/>}
        </li>
      })}
    </ul>}
    {review?.preview && <AdminDialog title="导入预览" onClose={() => { if (!busy) setReview(undefined) }}>
      <section className="ad-form share-preview">
        <p>确认后新建一批资料，不覆盖现有资产。<br/>{review.filename}</p>
        <dl aria-label="包内资料数量" className="share-counts">
          {(Object.keys(countLabels) as (keyof Counts)[]).map(key => <FragmentCount key={key} label={countLabels[key]} count={review.preview!.counts[key]}/>)}
        </dl>
        {!review.preview.collection_renames.length && !review.preview.tags.length && <p>没有名称冲突。</p>}
        {!!review.preview.collection_renames.length && <section><h3>合集改名</h3><ul>{review.preview.collection_renames.map(c => <li key={c.from}>{c.from} → {c.to}</li>)}</ul></section>}
        {!!review.preview.tags.length && <section><h3>标签处理</h3><ul>{review.preview.tags.map(tag => <li key={tag.from}>
          {tag.reuse ? `复用 ${tag.to}` : tag.from === tag.to ? tag.to : `${tag.from} → ${tag.to}`}
          {!!tag.aliases.length && <ul>{tag.aliases.map(alias => <li key={alias.from}>别名：{alias.from} → {alias.to}</li>)}</ul>}
        </li>)}</ul></section>}
        <p>本机购买授权不会随分享包转移。{review.preview.license_adjustments > 0 && `此包中的 ${review.preview.license_adjustments} 项购买标记不会导入。`}</p>
        {previewChanged && <p role="alert">预览已变化，请关闭后查看最新结果。</p>}
        <footer>
          <Button label="返回" isDisabled={busy} onClick={() => setReview(undefined)}/>
          <Button label="确认入库" variant="primary" isDisabled={busy || !!previewChanged} onClick={() => void enqueue(`share/jobs/${review.id}/confirm`, { preview_revision: review.preview_revision })}/>
        </footer>
      </section>
    </AdminDialog>}
  </section>
}

function FragmentCount({ label, count }: { label: string; count: number }) {
  return <><dt>{label}</dt><dd>{count}</dd></>
}
