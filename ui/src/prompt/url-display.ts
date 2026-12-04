export const PATH_DISPLAY_BUDGET = 40

export interface UrlDisplay {
  host: string
  path: string
  badge: string
  valid: boolean
}

export function urlDisplay(raw: string): UrlDisplay {
  try {
    const parsed = new URL(raw)
    const pathname = parsed.pathname === '/' ? '' : parsed.pathname
    const path = pathname.length <= PATH_DISPLAY_BUDGET
      ? pathname
      : `${pathname.slice(0, Math.ceil((PATH_DISPLAY_BUDGET - 1) / 2))}…${pathname.slice(-Math.floor((PATH_DISPLAY_BUDGET - 1) / 2))}`
    const params = [...parsed.searchParams].length
    const badge = [params ? `+${params} ${params === 1 ? 'param' : 'params'}` : '', parsed.hash ? '# fragment' : '']
      .filter(Boolean).join(' · ')

    return { host: parsed.host, path, badge, valid: true }
  } catch {
    return { host: raw, path: raw, badge: '', valid: false }
  }
}
