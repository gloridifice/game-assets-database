import { useMemo, useState, type FormEvent } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { ChevronDown, ChevronRight, FolderTree, GitMerge, Pencil, Plus, Search, Tag, Trash2 } from 'lucide-react'
import { AdminDialog } from './ImportPanel'
import { WorkspaceHeading } from './ui/WorkspaceHeading'
import { adminApi, errorText, type TagInfo } from './adminClient'
import { useAdminResource, type AdminActions } from './adminHooks'

const readTags = (signal: AbortSignal) => adminApi<TagInfo[]>('tags', 'GET', undefined, signal)
type Node = { name: string; path: string; tag?: TagInfo; children: Map<string, Node> }
function tree(items: TagInfo[]) {
  const root = new Map<string, Node>()
  for (const tag of items) {
    let children = root
    let path = ''
    const parts = tag.name.split('/').map(part => part.trim()).filter(Boolean)
    for (const [index, part] of parts.entries()) {
      path = path ? path + '/' + part : part
      let node = children.get(part)
      if (!node) { node = { name: part, path, children: new Map() }; children.set(part, node) }
      if (index === parts.length - 1) node.tag = tag
      children = node.children
    }
  }
  return root
}

type Editor = { mode: 'add' | 'edit' | 'merge' | 'delete'; tag?: TagInfo }
function TagEditor({ editor, options, close, saved }: { editor: Editor; options: TagInfo[]; close: () => void; saved: () => void }) {
  const { mode, tag } = editor
  const [name, setName] = useState(mode === 'merge' ? '' : tag?.name ?? '')
  const [color, setColor] = useState(tag?.color || '#858585')
  const [aliases, setAliases] = useState(tag?.aliases?.join(', ') || '')
  const [description, setDescription] = useState(tag?.description || '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const title = { add: '创建标签', edit: '编辑标签', merge: '合并标签', delete: '删除标签' }[mode]
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (busy) return
    setBusy(true); setError('')
    try {
      const values = { color, aliases: [...new Set(aliases.split(/[,，]/).map(v => v.trim()).filter(Boolean))], description: description.trim() }
      if (mode === 'delete') await adminApi('tags', 'DELETE', { name: tag!.name })
      else if (mode === 'merge') await adminApi('tags', 'PATCH', { name: tag!.name, new_name: name })
      else if (mode === 'add') await adminApi('tags', 'POST', { name: name.trim(), ...values })
      else await adminApi('tags', 'PATCH', { name: tag!.name, new_name: name.trim(), ...values })
      saved(); close()
    } catch (e) { setError(errorText(e)); setBusy(false) }
  }
  return <AdminDialog title={title} onClose={close}><form className="ad-form" onSubmit={submit}>
    {mode === 'delete' ? <p>删除「{tag!.name}」并移除它在 {tag!.count} 个资产、{tag!.collection_count} 个合集上的关联？</p> :
     mode === 'merge' ? <><p>将「{tag!.name}」的资产和合集关联移入目标标签。</p>
      <label>合并到<select autoFocus required value={name} onChange={e=>setName(e.target.value)}><option value="">选择目标标签</option>
        {options.filter(t=>t.name!==tag!.name).map(t=><option key={t.name}>{t.name}</option>)}</select></label></> :
     <><label>标签路径<input autoFocus required value={name} onChange={e=>setName(e.target.value)} placeholder="Theme/Nature/Forest" /></label>
       <label>别名 <small>用逗号分隔</small><input value={aliases} onChange={e=>setAliases(e.target.value)} placeholder="森林, woods" /></label>
       <label>描述<textarea rows={2} value={description} onChange={e=>setDescription(e.target.value)} /></label>
       <label className="ad-color">颜色<input type="color" value={color} onChange={e=>setColor(e.target.value)} /></label></>}
    {error && <p className="ad-error" role="alert">{error}</p>}
    <footer><Button label="取消" onClick={close}/><Button variant="primary" type="submit" label={busy?'正在保存…':mode==='delete'?'确认删除':mode==='merge'?'确认合并':'保存标签'} isDisabled={busy || (mode!=='delete' && !name.trim())}/></footer>
  </form></AdminDialog>
}

export function TagAdmin({ actions, onBrowse, onChanged }: { actions: AdminActions; onBrowse: (q:string)=>void; onChanged:()=>void }) {
  const {data, error} = useAdminResource(readTags, actions.version)
  const [filter, setFilter] = useState('')
  const [editor, setEditor] = useState<Editor>()
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set())
  const [descendants, setDescendants] = useState(true)
  const filtered = useMemo(()=>tree((data ?? []).filter(t=>(t.name+' '+(t.aliases ?? []).join(' ')+' '+(t.description??'')).toLowerCase().includes(filter.toLowerCase()))), [data,filter])
  const nodes = (items: Map<string, Node>, depth = 0): React.ReactNode => [...items.values()].sort((a,b)=>a.name.localeCompare(b.name, 'zh-CN')).map(n => {
    const parent = n.children.size > 0, closed = !filter && collapsed.has(n.path)
    const tag = n.tag
    return <li key={n.path}><div className="ad-tagrow" style={{paddingInlineStart: 8+depth*20}}>
      {parent ? <button className="ad-iconbutton" aria-label={closed?'展开':'折叠'} aria-expanded={!closed} onClick={()=>setCollapsed(prev=>{const next=new Set(prev); if(closed) next.delete(n.path); else next.add(n.path); return next})}>{closed ? <ChevronRight size={15}/> : <ChevronDown size={15}/>}</button> : <span className="ad-indent"/>}
      {parent ? <FolderTree size={16} className="ad-tag-symbol"/> : <Tag size={15} style={{color:tag?.color || 'var(--muted)'}}/>}
      <button className="ad-taglabel" title={tag?.description || n.path} onClick={()=>onBrowse((descendants?'tag:':'tag_exact:')+JSON.stringify(tag?.name ?? n.path))}>{n.name}</button>
      {!!tag?.aliases?.length && <span className="ad-alias">{tag.aliases.join(' · ')}</span>}
      <span className="ad-spacer"/>
      {tag && <><span className="ad-count">{tag.count} 资产{tag.collection_count > 0 && ` · ${tag.collection_count} 合集`}</span>
        <button className="ad-iconbutton" aria-label={'编辑 '+tag.name} title="编辑标签" onClick={()=>setEditor({mode:'edit',tag})}><Pencil size={15}/></button>
        <button className="ad-iconbutton" aria-label={'合并 '+tag.name} title="合并标签" disabled={(data?.length ?? 0)<2} onClick={()=>setEditor({mode:'merge',tag})}><GitMerge size={15}/></button>
        <button className="ad-iconbutton" aria-label={'删除 '+tag.name} title="删除标签" onClick={()=>setEditor({mode:'delete',tag})}><Trash2 size={15}/></button></>}
      </div>{parent && !closed && <ul>{nodes(n.children,depth+1)}</ul>}</li>
  })
  return <>
    <WorkspaceHeading kicker="TAXONOMY" title="标签管理" action={<Button label="创建标签" variant="primary" onClick={()=>setEditor({mode:'add'})}/>}>按命名空间整理标签，自定义资产的分类方式。</WorkspaceHeading>
    {error && <p className="ad-error" role="alert">{error}</p>}
    <section className="ad-block"><div className="ad-blockhead"><h2><Tag size={18}/>标签树 <small>{data?.length ?? 0}</small></h2>
      <label className="ad-search"><Search size={16}/><input aria-label="搜索标签" placeholder="搜索名称或别名" value={filter} onChange={e=>setFilter(e.target.value)}/></label></div>
      <div className="ad-toolbar"><label className="ad-check"><input type="checkbox" checked={descendants} onChange={e=>setDescendants(e.target.checked)}/>点击标签时包含子级</label></div>
      {filtered.size ? <ul className="ad-tree">{nodes(filtered)}</ul> : <div className="ad-empty"><Tag size={28}/><strong>{!data ? '正在读取标签…' : filter ? '没有匹配的标签' : '还没有标签'}</strong>
        {!filter && data && <button className="ad-text" onClick={()=>setEditor({mode:'add'})}><Plus size={15}/>创建第一个标签</button>}</div>}
    </section>
    {editor && <TagEditor editor={editor} options={data ?? []} close={()=>setEditor(undefined)} saved={()=>{actions.refresh();onChanged()}}/>}
  </>
}

