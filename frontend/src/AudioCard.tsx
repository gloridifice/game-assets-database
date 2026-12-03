import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Pause, Play } from 'lucide-react';
import type { Asset } from './types';
import './audio-card.css';

// A picker or inspector can coexist with the catalog. Only one of their players owns playback.
let active: HTMLAudioElement | null = null;
export function pauseAssetAudio() {
  active?.pause();
  active = null;
}

function time(seconds: number) {
  return `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;
}

interface Props {
  asset: Asset;
  description?: string;
  onName?: (multi: boolean, range: boolean) => void;
  highlighted?: boolean;
  actions?: ReactNode;
}

export function AudioCard({ asset, description, onName, highlighted, actions }: Props) {
  const ref = useRef<HTMLAudioElement>(null);
  const [playing, setPlaying] = useState(false);
  const [duration, setDuration] = useState(0);
  const [position, setPosition] = useState(0);
  const [failed, setFailed] = useState(false);
  const missing = asset.metadata?.status === 'missing';
  useEffect(() => {
    const el = ref.current;
    return () => { el?.pause(); if (active === el) active = null; };
  }, []);

  function play() {
    const el = ref.current;
    if (!el) return;
    if (!el.paused) { el.pause(); return; }
    pauseAssetAudio(); active = el;
    void el.play().catch((e: Error) => { if (e.name !== 'AbortError') setFailed(true); });
  }

  return <article className={'audio-card' + (highlighted ? ' is-selected' : '')}>
    <audio ref={ref} preload="metadata" src={missing ? undefined : `/api/assets/${asset.id}/file`}
      onLoadedMetadata={e => setDuration(Number.isFinite(e.currentTarget.duration) ? e.currentTarget.duration : 0)}
      onTimeUpdate={e => setPosition(e.currentTarget.currentTime)} onPlay={() => setPlaying(true)}
      onPause={() => setPlaying(false)} onEnded={() => setPlaying(false)} onError={() => setFailed(true)} />
    <button className="audio-play" disabled={failed || missing} aria-label={`${playing ? '暂停' : '播放'} ${asset.name}`} onClick={play}>
      {playing ? <Pause size={16}/> : <Play size={16}/>}
    </button>
    <div className="audio-track">
      {onName ? <button className="audio-name" title={asset.name} aria-label={'查看 ' + asset.name}
        onClick={e => onName(e.ctrlKey || e.metaKey, e.shiftKey)}>{asset.name}</button> : <strong className="audio-name" title={asset.name}>{asset.name}</strong>}
      {missing || failed ? <small role="status">{missing ? '文件缺失' : '无法播放此音频'}</small> : <div className="audio-transport">
        <input aria-label={'播放进度 ' + asset.name} type="range" min={0} max={duration || 1} step="0.01" value={position} disabled={!duration}
          onChange={e => { const t = Number(e.target.value); if (ref.current) ref.current.currentTime = t; setPosition(t); }}/>
        <small>{time(position)} / {duration ? time(duration) : '–:––'}</small>
      </div>}
      {description && <p className="card-description">{description}</p>}
    </div>
    {actions && <div className="audio-actions">{actions}</div>}
  </article>;
}
