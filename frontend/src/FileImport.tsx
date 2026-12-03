import { useState, type FormEvent } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { Upload } from 'lucide-react'
import { errorText } from './adminClient'

export function FileImport({ onClose, onImported }: { onClose:()=>void; onImported:()=>void }) {
  const [files, setFiles] = useState<File[]>([])
  const [busy, setBusy] = useState(false)
  const [progress, setProgress] = useState('')
  const [error, setError] = useState('')
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !files.length) return
    setError(''); setBusy(true)
    let finished = 0
    try {
      for (const file of files) {
        setProgress((finished + 1) + ' / ' + files.length + ' · ' + file.name)
        const response = await fetch('/api/import/file?name='+encodeURIComponent(file.name),{method:'POST',headers:{'Content-Type':'application/octet-stream'},body:file})
        if (!response.ok) {
          const body = await response.text()
          let reason = body
          try { reason = JSON.parse(body).error ?? body } catch { /* Text response. */ }
          throw new Error(file.name + ' · ' + reason)
        }
        finished++
      }
      onImported(); onClose()
    } catch (err) {
      setError(errorText(err)); setProgress(finished ? '已导入 '+finished+' 个文件' : '')
      setFiles(files.slice(finished)); setBusy(false)
    }
  }
  return <form className="ad-form" onSubmit={submit}>
    <div className="ad-hint"><Upload size={20}/><p>将所选文件复制到本地数据库的导入目录。需要保留文件之间的相对路径时，请索引整个目录。</p></div>
    <label>选择文件<input required type="file" multiple disabled={busy} onChange={e=>{setFiles(Array.from(e.target.files??[]));setError('');setProgress('')}}/></label>
    {files.length>0 && <small>{files.length} 个待导入文件</small>}
    {progress && <p role="status">{progress}</p>}
    {error && <p role="alert" className="ad-error">{error}</p>}
    <footer><Button label="关闭" isDisabled={busy} onClick={onClose}/><Button label={busy?'导入中…':'导入文件'} variant="primary" type="submit" isDisabled={busy || !files.length}/></footer>
  </form>
}

