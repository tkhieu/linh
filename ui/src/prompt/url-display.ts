export const PATH_DISPLAY_BUDGET = 40

export interface UrlDisplay {
  host: string
  path: string
  badge: string
  valid: boolean
}

export function urlDisplay(raw: string): UrlDisplay {
  const fallback = { host: raw, path: raw, badge: '', valid: false }
  try {
    const parsed = new URL(raw)
    if (parsed.protocol === 'file:') {
      let readablePath = parsed.pathname
      try { readablePath = decodeURIComponent(readablePath) } catch { /* keep the original path */ }
      const filename = readablePath.split('/').filter(Boolean).at(-1) ?? readablePath
      return { host: filename, path: readablePath, badge: '', valid: true }
    }
    if (!parsed.host) return fallback
    const pathname = parsed.pathname === '/' ? '' : parsed.pathname
    const path = pathname.length <= PATH_DISPLAY_BUDGET
      ? pathname
      : `${pathname.slice(0, Math.ceil((PATH_DISPLAY_BUDGET - 1) / 2))}…${pathname.slice(-Math.floor((PATH_DISPLAY_BUDGET - 1) / 2))}`
    const params = [...parsed.searchParams].length
    const badge = [params ? `+${params} ${params === 1 ? 'param' : 'params'}` : '', parsed.hash ? '# fragment' : '']
      .filter(Boolean).join(' · ')

    return { host: parsed.host, path, badge, valid: true }
  } catch {
    return fallback
  }
}
