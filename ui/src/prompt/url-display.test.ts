import { describe, expect, it } from 'vitest'
import { PATH_DISPLAY_BUDGET, urlDisplay } from './url-display'

describe('urlDisplay', () => {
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

  it('never truncates even a very long single host label', () => {
    const host = `${'a'.repeat(60)}.example`
    expect(urlDisplay(`https://${host}/p`).host).toBe(host)
  })
})
