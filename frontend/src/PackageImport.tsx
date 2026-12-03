import { useState, type FormEvent } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { PackageOpen } from 'lucide-react'
import { api } from './types'
import { adminApi, errorText } from './adminClient'

export function PackageImport({ onClose, onImported }: { onClose: () => void; onImported: (collectionId: number) => void }) {
  const [source, setSource] = useState('zip')
  const [file, setFile] = useState<File | null>(null)
  const [path, setPath] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy || (source === 'zip' ? !file : !path.trim())) return
    setError(''); setBusy(true)
    try {
      const result = source === 'zip'
        ? await api<{ collection_id: number }>('/api/import/package', { method: 'POST', headers: { 'Content-Type': 'application/zip' }, body: file })
        : await adminApi<{ collection_id: number }>('import/package/path', 'POST', { path: path.trim() })
      onImported(result.collection_id); onClose()
    } catch (err) { setError(errorText(err)); setBusy(false) }
  }
  return <form className="ad-form" onSubmit={submit}>
    <div className="ad-hint"><PackageOpen size={20}/><p>在根目录放置 meta.import.json。只导入清单列出的资产。请填写合集的 license 和声明原文；成员默认继承，只在授权不同时单独填写。</p></div>
    <label>合集包来源<select value={source} disabled={busy} onChange={e => { setSource(e.target.value); setError('') }}>
      <option value="zip">上传 ZIP</option><option value="local">服务端文件夹或 ZIP</option>
    </select></label>
    {source === 'zip'
      ? <label>合集 ZIP（最多 128 MiB）<input type="file" accept=".zip,application/zip" required disabled={busy} onChange={e => setFile(e.target.files?.[0] ?? null)}/></label>
      : <label>合集包绝对路径<input required placeholder={'D:\\GameAssets\\Harbor'} value={path} disabled={busy} onChange={e => setPath(e.target.value)}/></label>}
    {error && <p role="alert" className="ad-error">{error}</p>}
    <footer><Button label="取消" onClick={onClose} isDisabled={busy}/><Button label={busy ? '正在导入…' : '导入合集'} type="submit" variant="primary" isDisabled={busy || (source === 'zip' ? !file : !path.trim())}/></footer>
  </form>
}
