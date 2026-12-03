import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { Button } from '@astryxdesign/core/Button';
import { Copy } from 'lucide-react';
import { api, type License, type Permission } from './types';

export const permissions: Record<Permission, string> = {
  commercial: '可以商用', personal: '仅限个人使用', none: '个人及商用均不可用', unknown: '授权未知',
};
export const unknownLicense: License = { type: 'Unknown', statement: '', permission: 'unknown', purchased: false };
export const licenseTypeLabel = (type: string) => type === 'Proprietary' ? '商业专有授权' : type === 'Unknown' ? '未知许可证' : type;

export function PermissionFilter({value, change}: {value?: Permission; change: (p?: Permission) => void}) {
  return <select aria-label="按使用权限筛选" value={value ?? ''} onChange={e => change(e.target.value as Permission || undefined)}>
    <option value="">全部使用权限</option>
    {Object.entries(permissions).map(([p,label]) => <option key={p} value={p}>{label}</option>)}
  </select>;
}

export function LicenseFields({value, change}: {value: License; change: (l: License) => void}) {
  const presets = useQuery({queryKey:['license-presets'], queryFn: () => api<{presets: Pick<License,'type'|'permission'>[]}>('/api/licenses'), staleTime: Infinity});
  const find = (type: string) => presets.data?.presets.find(p => p.type.toLowerCase() === type.trim().toLowerCase());
  const preset = find(value.type);
  const proprietary = value.type.trim().toLowerCase() === 'proprietary';
  const fixed = !!preset && !proprietary;
  function setType(type: string) {
    change({...value, type, permission: find(type)?.permission ?? 'unknown', purchased:false});
  }
  return <fieldset>
    <legend>许可证</legend>
    <label>许可证类型<select disabled={!presets.data} value={preset?.type ?? ''} onChange={e => setType(e.target.value)}>
      {presets.data?.presets.map(p => <option key={p.type} value={p.type}>{licenseTypeLabel(p.type)}</option>)}
      <option value="">自定义许可证</option>
    </select></label>
    {!preset && !presets.isPending && <label>自定义类型名称<input value={value.type} required maxLength={256} onChange={e => setType(e.target.value)}/></label>}
    {presets.isError && <small role="alert">无法载入预设，仍可输入许可证名称。</small>}
    {proprietary && <label>商用授权<select value={value.purchased?'yes':'no'} onChange={e => change({...value,purchased:e.target.value==='yes',permission:e.target.value==='yes'?'commercial':'unknown'})}>
      <option value="no">无已确认的商用授权</option><option value="yes">已购商用授权</option>
    </select></label>}
    <label>使用权限<select disabled={fixed || value.purchased} value={fixed ? preset.permission : value.permission} onChange={e => change({...value,permission:e.target.value as Permission})}>
      {Object.entries(permissions).filter(([p]) => !proprietary || value.purchased || p!=='commercial').map(([p,label]) => <option key={p} value={p}>{label}</option>)}
    </select></label>
    <label>声明原文<textarea rows={3} placeholder="粘贴作者、来源及许可声明；无可靠原文时留空" value={value.statement} onChange={e => change({...value,statement:e.target.value})}/></label>
  </fieldset>;
}

export function LicenseStatement({ statement }: { statement?: string }) {
  const [feedback, setFeedback] = useState('');
  async function copy(text: string) {
    try { await navigator.clipboard.writeText(text); setFeedback('已复制声明'); }
    catch { setFeedback('请选中声明文字复制'); }
  }
  if (!statement) return <p className="license-statement-empty">未提供声明原文</p>;
  return (
    <div className="license-statement">
      <p style={{ whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{statement}</p>
      <div className="license-statement-actions">
        <Button variant="ghost" size="sm" icon={<Copy size={16} aria-hidden="true" />} label="复制声明" onClick={() => copy(statement)} />
        <small role="status">{feedback}</small>
      </div>
    </div>
  );
}

export function LicenseDetails({license}: {license?: License | null}) {
  return <section aria-label="许可证与声明">
    <strong>{licenseTypeLabel(license?.type ?? 'Unknown')}</strong> · {permissions[license?.permission ?? 'unknown']}{license?.purchased && ' · 已购商用授权'}
    <LicenseStatement key={license?.statement} statement={license?.statement} />
  </section>;
}
