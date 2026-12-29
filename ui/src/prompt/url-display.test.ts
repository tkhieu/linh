import { describe, expect, it } from 'vitest'
import { PATH_DISPLAY_BUDGET, urlDisplay } from './url-display'

describe('urlDisplay', () => {
  it('shows a decoded local filename and readable path', () => {
    expect(urlDisplay('file:///tmp/Ti%E1%BA%BFng%20Vi%E1%BB%87t%20%23%3F%25.html')).toEqual({
      host: 'Tiếng Việt #?%.html', path: '/tmp/Tiếng Việt #?%.html', badge: '', valid: true,
    })
  })
  it('makes controls and zero-width characters visible without hiding ordinary Unicode', () => {
    const display = urlDisplay('file:///tmp/Ca%CC%81%20Vi%E1%BB%87t%20report%E2%80%AEflh%E2%80%8B%0A%C2%9F.html')
    expect(display.host).toBe('Cá Việt report%E2%80%AEflh%E2%80%8B%0A%C2%9F.html')
    expect(display.path).toBe('/tmp/Cá Việt report%E2%80%AEflh%E2%80%8B%0A%C2%9F.html')
    for (const control of ['%D8%9C', '%E2%80%8E', '%E2%80%8F', '%E2%80%AA', '%E2%80%AB', '%E2%80%AC', '%E2%80%AD', '%E2%80%AE', '%E2%81%A6', '%E2%81%A7', '%E2%81%A8', '%E2%81%A9', '%E2%80%A8', '%E2%80%A9', '%E2%81%A2', '%EF%B8%8F', '%EF%BB%BF']) {
      const shown = urlDisplay(`file:///tmp/x${control}.html`)
      expect(shown.host).toContain(control)
      expect(shown.path).toContain(control)
    }
  })
  it('keeps encoded path separators escaped inside a filename', () => {
    expect(urlDisplay('file:///tmp/report%2Fpart%5Cname.html')).toEqual({
      host: 'report%2Fpart%5Cname.html', path: '/tmp/report%2Fpart%5Cname.html', badge: '', valid: true,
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
