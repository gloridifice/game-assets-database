import { useCallback, useEffect, useState } from 'react'
import { errorText } from './adminClient'

export function useAdminResource<T>(read: (signal: AbortSignal) => Promise<T>, version: number, pollMs = 0) {
  const [data, setData] = useState<T>()
  const [error, setError] = useState('')
  useEffect(() => {
    const ctl = new AbortController()
    let timeout: ReturnType<typeof setTimeout>
    const update = async () => {
      try {
        const result = await read(ctl.signal)
        if (!ctl.signal.aborted) { setData(result); setError('') }
      } catch (e) { if (!ctl.signal.aborted) setError(errorText(e)) }
      if (pollMs && !ctl.signal.aborted) timeout = setTimeout(update, pollMs)
    }
    void update()
    return () => { ctl.abort(); clearTimeout(timeout) }
  }, [version, pollMs, read])
  return { data, error }
}
export function useAdminAction(onChanged: () => void) {
  const [version, setVersion] = useState(0)
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [failure, setFailure] = useState('')
  const refresh = useCallback(() => setVersion(n => n + 1), [])
  const run = async (action: () => Promise<unknown>, done: string) => {
    if (busy) return false
    setBusy(true); setNotice(''); setFailure('')
    try { await action(); setNotice(done); refresh(); onChanged(); return true }
    catch (e) { setFailure(errorText(e)); return false }
    finally { setBusy(false) }
  }
  const feedback = failure ? <p className="ad-error" role="alert">{failure}</p> :
    notice ? <p className="ad-notice" role="status">{notice}</p> : null
  return { version, busy, run, refresh, feedback }
}
export type AdminActions = ReturnType<typeof useAdminAction>

