import { useState, type ReactNode, type FormEvent } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { FolderInput } from 'lucide-react'
import { DialogFrame } from './ui/Panels'
import { SegmentedControl } from './ui/SegmentedControl'
import { adminApi, errorText, type RootConfig } from './adminClient'
import { FileImport } from './FileImport'
import { PackageImport } from './PackageImport'
import './admin.css'

export function AdminDialog({ title, children, onClose }: { title: string; children: ReactNode; onClose: () => void }) {
  return <DialogFrame admin title={title} close={onClose}>{children}</DialogFrame>
}

interface RootFormProps {
  onClose: () => void
  onImported: (collectionId?: number) => void
  root?: RootConfig
}

export function ImportPanel({ onClose, onImported, root }: RootFormProps) {
  const [mode, setMode] = useState<'directory' | 'files' | 'package'>('directory')
  const [path, setPath] = useState(root?.path ?? '')
  const [name, setName] = useState(root?.name ?? '')
  const [ignores, setIgnores] = useState(root?.ignores?.join('\n') ?? '')
  const [recursive, setRecursive] = useState(root?.recursive ?? true)
  const [enabled, setEnabled] = useState(root?.enabled ?? true)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const submit = async (event?: FormEvent) => {
    event?.preventDefault()
    if (busy || !path.trim()) return
    setBusy(true)
    setError('')
    const config = {
      name: name.trim() || undefined, path: path.trim(), recursive, enabled,
      ignores: ignores.split(/[,，\n]/).map(i => i.trim()).filter(Boolean),
    }
    try {
      await adminApi(root ? 'roots/' + root.id : 'roots', root ? 'PATCH' : 'POST', config)
      onImported()
      onClose()
    } catch (err) {
      setError(errorText(err))
      setBusy(false)
    }
  }
  return <AdminDialog title={root ? '编辑资源目录' : '导入资产'} onClose={onClose}>
    {!root && <div className="import-modes"><SegmentedControl label="导入方式" value={mode} onChange={setMode}
      options={[{value:'directory', label:'本地目录'}, {value:'files', label:'选择文件'}, {value:'package', label:'合集包'}] as const} /></div>}
    {mode==='package' ? <PackageImport onClose={onClose} onImported={onImported}/> : mode==='files' ? <FileImport onClose={onClose} onImported={onImported}/> : <form className="ad-form" onSubmit={submit}>
      <div className="ad-hint"><FolderInput size={20}/><p>{root?.package ? '重扫只检查已导入清单中的文件。要添加文件，请重新导入合集包。' : '索引本机目录中的游戏资产，原始文件保留在当前位置。'}</p></div>
      <label>目录路径<input readOnly={root?.package} autoFocus={!root?.package} required autoComplete="off" placeholder={'D:\\GameAssets\\Environment'} value={path} onChange={e => setPath(e.target.value)} /></label>
      <label>显示名称 <small>可选</small><input value={name} placeholder="默认使用目录名" onChange={e => setName(e.target.value)} /></label>
      {!root?.package && <CheckboxInput label="扫描子目录" value={recursive} onChange={setRecursive}/>}
      {root && <CheckboxInput label="启用索引" value={enabled} onChange={setEnabled}/>}
      {!root?.package && <details className="ad-details"><summary>忽略规则</summary><label>每行输入一个规则<textarea value={ignores} rows={3} placeholder="例如：*.tmp" onChange={e => setIgnores(e.target.value)} /></label></details>}
      {error && <div className="ad-error" role="alert">{error}</div>}
      <footer><Button label="取消" onClick={onClose} /><Button variant="primary" label={busy ? '正在保存…' : root ? '保存修改' : '添加并扫描'} type="submit" isDisabled={busy || !path.trim()} /></footer>
    </form>}
  </AdminDialog>
}
export default ImportPanel

