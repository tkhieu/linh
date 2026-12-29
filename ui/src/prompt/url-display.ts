export const PATH_DISPLAY_BUDGET = 40

export interface UrlDisplay {
  host: string
  path: string
  badge: string
  valid: boolean
}

const unsafeFileCharacter = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}]/u

function safeFileSegment(segment: string): string {
  let decoded = segment
  try {
    decoded = decodeURIComponent(segment.replace(/%2f|%5c/gi, (escaped) => `%25${escaped.slice(1).toUpperCase()}`))
  } catch { /* keep encoded bytes visible when the segment is malformed */ }
  return [...decoded].map((character) => unsafeFileCharacter.test(character) ? encodeURIComponent(character).toUpperCase() : character).join('')
}

export function urlDisplay(raw: string): UrlDisplay {
  const fallback = { host: raw, path: raw, badge: '', valid: false }
  try {
    const parsed = new URL(raw)
    if (parsed.protocol === 'file:') {
      const segments = parsed.pathname.split('/').map(safeFileSegment)
      const readablePath = segments.join('/')
      const filename = segments.filter(Boolean).at(-1) ?? readablePath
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
