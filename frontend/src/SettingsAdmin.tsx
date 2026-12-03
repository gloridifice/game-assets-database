import { useState } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { ArchiveRestore, Cable, Copy, Database, Download, HardDrive, Palette, Save } from 'lucide-react'
import { AdminDialog } from './ImportPanel'
import { CatalogShare } from './CatalogShare'
import { WorkspaceHeading } from './ui/WorkspaceHeading'
import { readAppearance, setAppearance, type Appearance } from './ui/appearance'
import { adminApi, dateLabel, errorText, type Settings } from './adminClient'
import { useAdminResource, type AdminActions } from './adminHooks'
import { formatBytes } from './types'

type Backup = { name:string; path:string; size:number; created_at:number }
const readSettings = (signal: AbortSignal) => Promise.all([
  adminApi<Settings>('settings','GET',undefined,signal), adminApi<Backup[]>('backups','GET',undefined,signal)
])
export function SettingsAdmin({ actions, onChanged }: { actions:AdminActions; onChanged: () => void }) {
  const {data,error} = useAdminResource(readSettings,actions.version)
  const [theme,setTheme] = useState(readAppearance)
  const [limit,setLimit] = useState('')
  const [dialog,setDialog] = useState<'restore'|'cache'>()
  const [restorePath,setRestorePath] = useState('')
  const [restoring,setRestoring] = useState(false)
  const [restoreError,setRestoreError] = useState('')
  const [copied,setCopied] = useState(false)
  const settings = data?.[0]
  const config = settings ? JSON.stringify({mcpServers:{'game-database':{command:settings.mcp_command,args:settings.mcp_args,env:settings.mcp_env}}},null,2) : ''
  const requestRestore = (path: string) => {setRestorePath(path);setRestoreError('');setDialog('restore')}
  const restore = async () => {
    setRestoring(true);setRestoreError('')
    try { await adminApi('restore','POST',{path:restorePath.trim()}); location.reload() }
    catch(e) { setRestoreError(errorText(e));setRestoring(false) }
  }
  return <>
    <WorkspaceHeading kicker="PREFERENCES" title="设置">管理主题、本地数据库、预览缓存与 MCP 接入。</WorkspaceHeading>
    {error && <p className="ad-error" role="alert">{error}</p>}
    <section className="ad-block"><div className="ad-blockhead"><h2><Palette size={18}/>界面偏好</h2></div>
      <div className="ad-settingrow"><div><strong>主题</strong><p>Motion UI · Neutral</p></div>
        <select aria-label="主题" value={theme} onChange={e=>{const next=e.target.value as Appearance;setTheme(next);setAppearance(next)}}><option value="light">浅色</option><option value="dark">深色</option><option value="system">跟随系统</option></select></div>
    </section>
    {settings && <>
    <section className="ad-block"><div className="ad-blockhead"><h2><HardDrive size={18}/>索引与预览</h2></div>
      <div className="ad-settingrow"><div><strong>监听资源目录</strong><p>文件发生变化后自动更新索引。</p></div>
        <label className="ad-check"><input type="checkbox" checked={settings.watch_enabled} disabled={actions.busy} onChange={e=>void actions.run(()=>adminApi('settings','PATCH',{watch_enabled:e.target.checked}),'监听设置已保存')}/>启用</label></div>
      <div className="ad-settingrow"><div><strong>缩略图缓存</strong><p className="ad-path">{settings.cache_path}</p><small>已使用 {formatBytes(settings.cache_size_bytes)}</small></div>
        <Button label="清理缓存" onClick={()=>setDialog('cache')}/></div>
      <div className="ad-settingrow"><label htmlFor="ad-cache-limit"><strong>缓存容量上限</strong></label><form className="ad-inline" onSubmit={e=>{e.preventDefault();void actions.run(()=>adminApi('settings','PATCH',{cache_limit_mb:Number(limit || settings.cache_limit_mb)}),'容量上限已保存')}}>
        <input id="ad-cache-limit" className="ad-number" type="number" min="1" step="1" required value={limit || settings.cache_limit_mb} onChange={e=>setLimit(e.target.value)}/><span>MB</span>
        <button className="ad-iconbutton" type="submit" disabled={actions.busy} title="保存容量上限" aria-label="保存容量上限"><Save size={17}/></button></form></div>
    </section>
    <section className="ad-block"><div className="ad-blockhead"><h2><Database size={18}/>数据库</h2></div>
      <div className="ad-settingrow"><div><strong>数据库文件</strong><p className="ad-path">{settings.database_path}</p></div></div>
      <div className="ad-settingrow"><div><strong>导出元数据</strong><p>JSON 包含完整数据表，CSV 包含资产表。</p></div>
        <div className="ad-inline"><a className="ad-linkbutton" href="/api/export?format=json" download>JSON <Download size={14}/></a><a className="ad-linkbutton" href="/api/export?format=csv" download>CSV <Download size={14}/></a></div></div>
      <div className="ad-settingrow"><div><strong>数据库备份</strong><p>保存索引、人工标注、合集封面、关系和资源目录配置。</p></div>
        <div className="ad-inline"><Button label="从路径恢复" onClick={()=>requestRestore('')}/><Button label="创建备份" variant="primary" isDisabled={actions.busy} onClick={()=>void actions.run(()=>adminApi('backup','POST',{}),'数据库备份已创建')}/></div></div>
      {!!data?.[1].length && <ul className="ad-backups">{data[1].map(b=><li key={b.name}><Database size={16}/><div><strong>{b.name}</strong><p>{dateLabel(b.created_at)} · {formatBytes(b.size)}</p></div><span className="ad-spacer"/>
        <a className="ad-iconbutton" aria-label={'下载 '+b.name} title="下载备份" href={'/api/backups/'+encodeURIComponent(b.name)} download><Download size={16}/></a>
        <button className="ad-iconbutton" aria-label={'恢复 '+b.name} title="恢复备份" onClick={()=>requestRestore(b.path)}><ArchiveRestore size={16}/></button></li>)}</ul>}
    </section>
    <CatalogShare onImported={onChanged}/>
    <section className="ad-block"><div className="ad-blockhead"><h2><Cable size={18}/>MCP 接入</h2>
      <button className="ad-text" onClick={async()=>{try{await navigator.clipboard.writeText(config);setCopied(true)}catch{setCopied(false);const node=document.querySelector<HTMLPreElement>('.ad-code');if(node){const range=document.createRange();range.selectNodeContents(node);const sel=getSelection();sel?.removeAllRanges();sel?.addRange(range)}}}}><Copy size={15}/>{copied?'已复制':'复制配置'}</button></div>
      <p className="ad-inset">将以下配置添加到支持 stdio 的 MCP 客户端，即可查询当前资产库。</p><pre tabIndex={0} className="ad-code">{config}</pre></section>
    </>}
    {dialog==='cache' && <AdminDialog title="清理缩略图缓存" onClose={()=>setDialog(undefined)}><div className="ad-form"><p>清理已生成的缩略图，后续预览时重新生成。</p><footer><Button label="取消" onClick={()=>setDialog(undefined)}/><Button label="清理缓存" variant="primary" isDisabled={actions.busy} onClick={()=>{setDialog(undefined);void actions.run(()=>adminApi('cache/clear','POST',{}),'缩略图缓存已清理')}}/></footer></div></AdminDialog>}
    {dialog==='restore' && <AdminDialog title="从备份恢复" onClose={()=>{if(!restoring)setDialog(undefined)}}><form className="ad-form" onSubmit={e=>{e.preventDefault();void restore()}}>
      <p>恢复将替换当前数据库中的索引、标注和配置。恢复后页面会重新加载。</p><label>备份文件路径<input autoFocus required value={restorePath} onChange={e=>setRestorePath(e.target.value)} placeholder="D:\\Backups\\catalog.sqlite3"/></label>
      {restoreError && <p className="ad-error" role="alert">{restoreError}</p>}
      <footer><Button label="取消" isDisabled={restoring} onClick={()=>setDialog(undefined)}/><Button label={restoring?'恢复中…':'确认恢复'} variant="primary" type="submit" isDisabled={restoring || !restorePath.trim()}/></footer></form></AdminDialog>}
  </>
}

