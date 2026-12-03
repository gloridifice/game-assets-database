import { useState } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { Badge } from '@astryxdesign/core/Badge'
import { Activity, Box, CircleCheck, Clock3, Folder, FolderGit2, FolderInput, FolderOpen, Pause, Pencil, Play, RefreshCw, Search, Square, Trash2 } from 'lucide-react'
import { AdminDialog, ImportPanel } from './ImportPanel'
import { adminApi, dateLabel, type RootConfig, type ScanJob } from './adminClient'
import { useAdminAction, useAdminResource, type AdminActions } from './adminHooks'
import { TagAdmin } from './TagAdmin'
import { SettingsAdmin } from './SettingsAdmin'
import { WorkspaceHeading } from './ui/WorkspaceHeading'
import { type Asset, formatDate } from './types'
import './admin.css'

export type AdminPage = 'tags' | 'projects' | 'index' | 'settings'
interface AdminProps {page:AdminPage; onBrowse:(query:string)=>void; onImport:()=>void; onChanged:()=>void}
const readIndex = (signal: AbortSignal) => Promise.all([adminApi<RootConfig[]>('roots','GET',undefined,signal),adminApi<ScanJob[]>('index/jobs','GET',undefined,signal)])
const statusLabels:Record<string,string> = { queued:'等待中',running:'扫描中',completed:'已完成',failed:'失败',cancelled:'已取消',idle:'就绪',disabled:'已停用' }
function statusText(status:string){return statusLabels[status] ?? status}
const readProjects = (signal: AbortSignal) => adminApi<Asset[]>('projects','GET',undefined,signal)
function Status({value}:{value:string}) {
  const variant = value === 'failed' ? 'error' : 'neutral'
  const icon = value === 'completed' ? <CircleCheck size={13}/> : value === 'running' ? <RefreshCw size={13}/> : value === 'queued' ? <Clock3 size={13}/> : undefined
  return <Badge label={statusText(value)} variant={variant} icon={icon}/>
}
function IndexView({actions,onImport,onChanged}:{actions: AdminActions;onImport:()=>void;onChanged:()=>void}) {
  const {data,error} = useAdminResource(readIndex,actions.version,2200)
  const [editing,setEditing] = useState<RootConfig>()
  const [remove,setRemove] = useState<RootConfig>()
  const [jobFilter,setJobFilter] = useState('')
  const roots = data?.[0] ?? [], jobs=data?.[1] ?? []
  const visibleJobs = jobs.filter(j=>!jobFilter||j.status===jobFilter)
  const scan=(rootId:string)=>actions.run(()=>adminApi('roots/'+rootId+'/rescan','POST',{}),'已提交重新扫描任务')
  return <>
    <WorkspaceHeading kicker="INDEX JOBS" title="索引与任务" action={<Button variant="primary" label="添加资源目录" onClick={onImport}/>}>管理资源目录，查看扫描进度和结果。</WorkspaceHeading>
    {error && <p className="ad-error" role="alert">{error}</p>}
    <section className="ad-block"><div className="ad-blockhead"><h2><FolderOpen size={18}/>资源目录 <small>{roots.length}</small></h2><button className="ad-iconbutton" title="刷新" aria-label="刷新目录及任务" onClick={actions.refresh}><RefreshCw size={16}/></button></div>
      {roots.length ? <ul className="ad-rootlist">{roots.map(root=>{
        const busy=jobs.some(j=>j.rootId===root.id && ['running','queued'].includes(j.status))
        return <li key={root.id}><div className="ad-tileicon"><Folder size={21}/></div><div className="ad-rootinfo"><strong>{root.name}</strong><p className="ad-path">{root.path}</p>
          {root.status==='snapshot' ? <p>{root.assetCount} 个资产 · 整库分享快照，不重新扫描</p> :
          <div className="ad-facts">{root.assetCount} 个资产 <span>·</span> {root.package?'仅扫描清单文件':root.recursive?'递归扫描':'仅当前目录'} <span>·</span> {root.lastScanAt?dateLabel(root.lastScanAt):'尚未完成扫描'}</div>}</div>
          {root.status!=='snapshot' && <div className="ad-rootactions"><Status value={root.enabled?root.status:'disabled'}/>
          <button className="ad-iconbutton" title="重新扫描" aria-label={'重新扫描 '+root.name} disabled={actions.busy||busy||!root.enabled} onClick={()=>void scan(root.id)}><RefreshCw size={16}/></button>
          <button className="ad-iconbutton" title={root.enabled?'停用':'启用'} aria-label={(root.enabled?'停用 ':'启用 ')+root.name} disabled={actions.busy} onClick={()=>void actions.run(()=>adminApi('roots/'+root.id,'PATCH',{enabled:!root.enabled}),root.enabled?'已停用目录':'已启用目录')}>{root.enabled?<Pause size={15}/>:<Play size={15}/>}</button>
          <button className="ad-iconbutton" title="编辑目录" aria-label={'编辑 '+root.name} onClick={()=>setEditing(root)}><Pencil size={15}/></button>
          <button className="ad-iconbutton" title="移除目录" aria-label={'移除 '+root.name} disabled={busy || actions.busy} onClick={()=>setRemove(root)}><Trash2 size={15}/></button></div>}</li>
      })}</ul> : <div className="ad-empty"><FolderInput size={30}/><strong>{data?'尚未添加资源目录':'正在读取目录…'}</strong>{data && <button className="ad-text" onClick={onImport}>选择本地资产路径</button>}</div>}
    </section>
    <section className="ad-block"><div className="ad-blockhead"><h2><Activity size={18}/>扫描任务</h2><select aria-label="按任务状态筛选" value={jobFilter} onChange={e=>setJobFilter(e.target.value)}><option value="">全部状态</option>{['running','queued','completed','failed','cancelled'].map(s=><option value={s} key={s}>{statusText(s)}</option>)}</select></div>
      {visibleJobs.length ? <div className="ad-table-scroll"><table className="ad-table"><thead><tr><th>资源目录 / 开始时间</th><th>状态</th><th>扫描结果</th><th>操作</th></tr></thead>
        <tbody>{visibleJobs.map(j=><tr key={j.id}><td><strong>{j.rootName}</strong><p>{dateLabel(j.startedAt)}</p></td><td><Status value={j.status}/></td>
          <td><span>已扫描 {j.scanned}</span><p>新增 {j.added} · 更新 {j.updated} · 跳过 {j.skipped} · 缺失 {j.missing}</p>
          {j.errors?.length>0 && <details className="ad-errors"><summary>{j.errors.length} 条错误</summary><ul>{j.errors.map((e,i)=><li key={i}>{e}</li>)}</ul></details>}</td>
          <td>{['running','queued'].includes(j.status) ? <button className="ad-text" disabled={actions.busy} onClick={()=>void actions.run(()=>adminApi('index/jobs/'+j.id+'/cancel','POST',{}),'已请求取消任务')}><Square size={13}/>取消</button> :
          <button className="ad-text" disabled={actions.busy || !roots.find(r=>r.id===j.rootId)?.enabled} onClick={()=>void scan(j.rootId)}><RefreshCw size={13}/>{j.status==='failed'?'重试':'重扫'}</button>}</td></tr>)}</tbody></table></div> :
        <div className="ad-empty"><Clock3 size={26}/><strong>{data?'没有此状态的扫描任务':'正在读取扫描任务…'}</strong></div>}
    </section>
    {editing && <ImportPanel root={editing} onClose={()=>setEditing(undefined)} onImported={()=>{actions.refresh();onChanged()}}/>}
    {remove && <AdminDialog title="移除资源目录" onClose={()=>setRemove(undefined)}><div className="ad-form"><p>从索引配置中移除「{remove.name}」？磁盘中的原始文件会保留。</p><code className="ad-path">{remove.path}</code><footer><Button label="取消" onClick={()=>setRemove(undefined)}/>
      <Button label="移除目录" variant="primary" onClick={()=>{setRemove(undefined);void actions.run(()=>adminApi('roots/'+remove.id,'DELETE'),'目录已移除')}}/></footer></div></AdminDialog>}
  </>
}

const engineName = (p:Asset) => {const engine=String(p.metadata?.engine ?? p.format ?? '');return ({godot:'Godot', unity:'Unity', unreal:'Unreal Engine'} as Record<string,string>)[engine.toLowerCase()] ?? engine}
function ProjectsView({actions,onImport,onBrowse}:{actions:AdminActions;onImport:()=>void;onBrowse:(query:string)=>void}) {
  const {data,error}=useAdminResource(readProjects,actions.version)
  const [q,setQ]=useState('')
  const filtered=(data??[]).filter(p=>(p.name+' '+engineName(p)+' '+p.path).toLowerCase().includes(q.toLowerCase()))
  return <><WorkspaceHeading kicker="ENGINE PROJECTS" title="引擎项目" action={<Button label="添加资源目录" variant="primary" onClick={onImport}/>}>浏览已索引的 Godot、Unity 和 Unreal 项目及其资源。</WorkspaceHeading>
    {error && <p className="ad-error" role="alert">{error}</p>}
    <section className="ad-block"><div className="ad-blockhead"><h2><FolderGit2 size={19}/>项目 <small>{data?.length??0}</small></h2><label className="ad-search"><Search size={16}/><input aria-label="搜索项目" placeholder="搜索项目或引擎" value={q} onChange={e=>setQ(e.target.value)}/></label></div>
      {filtered.length ? <div className="ad-projects">{filtered.map(p=><article key={p.id} className="ad-project"><div className="ad-projecttop"><div className="ad-tileicon"><Box size={23}/></div><span className="ad-engine">{engineName(p)} {String(p.metadata?.engine_version ?? '')}</span></div>
        <h3>{p.name}</h3><p className="ad-path" title={String(p.metadata?.project_path ?? p.path)}>{String(p.metadata?.project_path ?? p.path)}</p><div className="ad-facts">{typeof p.metadata?.asset_count === 'number' && <>{p.metadata.asset_count} 个资产 <span>·</span></>}索引于 {formatDate(p.updated_at)}</div>
        <button className="ad-linkbutton" onClick={()=>onBrowse('project:'+p.id)}>浏览项目资产</button></article>)}</div> :
        <div className="ad-empty"><FolderGit2 size={30}/><strong>{!data?'正在读取项目…':q?'没有匹配的项目':'尚未识别到引擎项目'}</strong>
          {!q && data && <button className="ad-text" onClick={onImport}>添加包含项目配置的目录</button>}</div>}</section></>
}

export function AdminViews(props: AdminProps) {
  return <AdminPageContents key={props.page} {...props}/>
}
function AdminPageContents({page,onImport,onBrowse,onChanged}: AdminProps) {
  const actions=useAdminAction(onChanged)
  return <div className="ad-page">{actions.feedback}
    {page==='index'?<IndexView actions={actions} onImport={onImport} onChanged={onChanged}/>:
    page==='projects'?<ProjectsView actions={actions} onBrowse={onBrowse} onImport={onImport}/>:
    page==='tags'?<TagAdmin actions={actions} onBrowse={onBrowse} onChanged={onChanged}/>:<SettingsAdmin actions={actions} onChanged={onChanged}/>}
  </div>
}

