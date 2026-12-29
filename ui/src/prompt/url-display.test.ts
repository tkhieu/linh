import { describe, expect, it } from 'vitest'
import { PATH_DISPLAY_BUDGET, urlDisplay } from './url-display'

describe('urlDisplay', () => {
  it('shows a decoded local filename and readable path', () => {
    expect(urlDisplay('file:///tmp/Ti%E1%BA%BFng%20Vi%E1%BB%87t%20%23%3F%25.html')).toEqual({
      host: 'Tiếng Việt #?%.html', path: '/tmp/Tiếng Việt #?%.html', badge: '', valid: true,
    })
  })
  it('keeps a short path unchanged and omits an empty query badge', () => {
    expect(urlDisplay('https://example.com/short')).toEqual({ host: 'example.com', path: '/short', badge: '', valid: true })
    expect(urlDisplay('https://example.com/').path).toBe('')
  })

  it('middle-truncates a long path while keeping the host intact', () => {
    const path = '/:x:/s/SmartDev-Sales/IQBRpt' + 'a'.repeat(80) + '055Ndkg'
    const display = urlDisplay(`https://tenant.sharepoint.com${path}`)
    expect(display.host).toBe('tenant.sharepoint.com')
    expect(display.path).toHaveLength(PATH_DISPLAY_BUDGET)
    expect(display.path.startsWith(path.slice(0, 20))).toBe(true)
    expect(display.path.endsWith(path.slice(-19))).toBe(true)
    expect(display.path.match(/…/g)).toHaveLength(1)
  })

  it('counts query entries and marks a fragment', () => {
    expect(urlDisplay('https://example.com/p?a=1&a=2&b=3#section').badge).toBe('+3 params · # fragment')
  })

  it('uses the actual host after userinfo without showing the userinfo as a host', () => {
    const display = urlDisplay('https://good.com@evil.com/x')
    expect(display.host).toBe('evil.com')
    expect(`${display.host}${display.path}${display.badge}`).not.toContain('good.com')
  })

  it('omits badges for empty trailing query and fragment delimiters', () => {
    expect(urlDisplay('https://example.com/p?').badge).toBe('')
    expect(urlDisplay('https://example.com/p#').badge).toBe('')
  })

  it('keeps a path at the budget and truncates one character past it', () => {
    const atBudget = `/${'a'.repeat(PATH_DISPLAY_BUDGET - 1)}`
    const overBudget = `${atBudget}b`
    expect(urlDisplay(`https://example.com${atBudget}`).path).toBe(atBudget)
    expect(urlDisplay(`https://example.com${overBudget}`).path).toHaveLength(PATH_DISPLAY_BUDGET)
    expect(urlDisplay(`https://example.com${overBudget}`).path).toContain('…')
  })

  it('keeps percent-encoded path characters as the URL parser emits them', () => {
    expect(urlDisplay('https://example.com/a%2Fb%20c').path).toBe('/a%2Fb%20c')
  })

  it('shows a singular query count', () => {
    expect(urlDisplay('https://example.com/p?a=1').badge).toBe('+1 param')
  })

  it('shows a fragment without query parameters', () => {
    expect(urlDisplay('https://example.com/p#section').badge).toBe('# fragment')
  })

  it('includes a non-default port in the parsed host', () => {
    expect(urlDisplay('https://example.com:8443/p').host).toBe('example.com:8443')
  })

  it('uses the parser’s punycode form for an IDN host', () => {
    expect(urlDisplay('https://bücher.example/p').host).toBe('xn--bcher-kva.example')
  })

  it('falls back to the raw string for an invalid URL', () => {
    expect(urlDisplay('not a URL')).toEqual({ host: 'not a URL', path: 'not a URL', badge: '', valid: false })
  })

  it('falls back to raw text when a non-http URL has no host', () => {
    const raw = 'mailto:person@example.com'
    expect(urlDisplay(raw)).toEqual({ host: raw, path: raw, badge: '', valid: false })
  })

  it('never truncates even a very long single host label', () => {
    const host = `${'a'.repeat(60)}.example`
    expect(urlDisplay(`https://${host}/p`).host).toBe(host)
  })
})
