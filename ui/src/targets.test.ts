import { describe, expect, it } from 'vitest'
import { chrome, firefox, firefoxWithProfiles, foxProfile, foxWork, work } from './test/fixtures'
import { deriveTargets, parseTargetKey, targetKey, unavailableTargetLabel, visibleTargets } from './targets'

describe('browser targets', () => {
  it('derives browser, Chromium profile, and private variants in stable order', () => {
    const targets = deriveTargets([chrome, firefox, chrome])
    expect(targets.map(({ label }) => label)).toEqual([
      'Google Chrome', 'Google Chrome (Private)', 'Google Chrome — Work',
      'Google Chrome — Work (Private)', 'Firefox', 'Firefox (Private)',
    ])
    expect(targets[2].target).toEqual(work)
    expect(new Set(targets.map(({ key }) => key)).size).toBe(targets.length)
  })

  it('derives Firefox, LibreWolf, and Zen profile and private targets', () => {
    const targets = deriveTargets([
      chrome, firefoxWithProfiles,
      { ...firefoxWithProfiles, id: 'librewolf', display_name: 'LibreWolf' },
      { ...firefoxWithProfiles, id: 'zen', display_name: 'Zen' },
    ])
    expect(targets.find(({ label }) => label === 'Google Chrome — Work')?.target.profile).toBe('Profile 1')
    for (const [id, name] of [['firefox', 'Firefox'], ['librewolf', 'LibreWolf'], ['zen', 'Zen']]) {
      expect(targets.filter(({ target }) => target.browser === id).map(({ label }) => label)).toEqual([
        name, `${name} (Private)`, `${name} — Fox Work`, `${name} — Fox Work (Private)`,
      ])
      expect(targets.find(({ target }) => target.browser === id && target.profile === foxProfile.id && target.private)?.key)
        .toBe(`${id}/${foxProfile.id}#private`)
    }
  })

  it('disambiguates duplicate names with folder hints', () => {
    const profiles = [
      { ...foxProfile, id: 'firefox-path:/profiles/first/alpha', kind: { kind: 'firefox_path' as const, value: '/profiles/first/alpha' }, display_name: 'Shared' },
      { ...foxProfile, id: 'firefox-path:/profiles/second/beta', kind: { kind: 'firefox_path' as const, value: '/profiles/second/beta' }, display_name: 'Shared' },
    ]
    const targets = deriveTargets([{ ...firefox, profiles }])
    expect(targets.filter(({ target }) => target.profile && !target.private).map(({ label }) => label)).toEqual([
      'Firefox — Shared (alpha)', 'Firefox — Shared (beta)',
    ])
    expect(targets.map(({ label }) => label).join(' ')).not.toContain('/profiles/')
  })

  it('filters exact targets, with an empty selection meaning all', () => {
    const targets = deriveTargets([chrome, firefox])
    expect(visibleTargets(targets, [targetKey(work)]).map(({ label }) => label)).toEqual(['Google Chrome — Work'])
    expect(visibleTargets(targets, [])).toEqual(targets)
  })

  it('round-trips human-readable browser, profile, and private keys', () => {
    const cases = [
      [{ browser: 'firefox', private: false }, 'firefox'],
      [{ browser: 'firefox', private: true }, 'firefox#private'],
      [{ browser: 'google-chrome', profile: 'Profile 1', private: false }, 'google-chrome/Profile 1'],
      [{ browser: 'google-chrome', profile: 'Profile 1', private: true }, 'google-chrome/Profile 1#private'],
      [foxWork, 'firefox/firefox-path:/profiles/Work Space/🦊'],
      [{ ...foxWork, private: true }, 'firefox/firefox-path:/profiles/Work Space/🦊#private'],
      [{ browser: 'firefox', profile: 'firefox-path:C:\\Users\\A B\\🦊', private: false }, 'firefox/firefox-path:C:\\Users\\A B\\🦊'],
      [{ browser: 'firefox', profile: 'firefox-path:/profiles/#private notes/🦊', private: true }, 'firefox/firefox-path:/profiles/#private notes/🦊#private'],
    ] as const
    for (const [target, key] of cases) {
      expect(targetKey(target)).toBe(key)
      expect(parseTargetKey(key)).toEqual(target)
    }
  })

  it('splits only the first profile separator and rejects malformed keys', () => {
    expect(parseTargetKey('chrome/Profile 1/Child#private')).toEqual({
      browser: 'chrome', profile: 'Profile 1/Child', private: true,
    })
    expect(parseTargetKey('chrome/')).toBeNull()
    expect(parseTargetKey('chrome#private#private')).toBeNull()
  })

  it('ignores stale keys when rendering targets', () => {
    const targets = deriveTargets([chrome, firefox])
    expect(visibleTargets(targets, ['retired-browser/Profile 9', 'firefox#private']))
      .toEqual([targets[5]])
  })

  it('keeps a Firefox path key intact when filtering shown targets', () => {
    const targets = deriveTargets([firefoxWithProfiles])
    expect(visibleTargets(targets, [targetKey(foxWork)]).map(({ target }) => target)).toEqual([foxWork])
    expect(unavailableTargetLabel({ ...foxWork, profile: 'firefox-path:/missing/🦊' }, targets))
      .toBe('Firefox — Profile unavailable')
  })

  it('falls back to all detected targets when every shown key is stale', () => {
    const targets = deriveTargets([chrome, firefox])
    expect(visibleTargets(targets, ['retired-browser/Profile 9'])).toEqual(targets)
  })

  it('restrictProfilePrivate keeps only the plain variant of each browser', () => {
    const targets = deriveTargets([chrome, firefox], true)
    expect(targets.map(({ label }) => label)).toEqual(['Google Chrome', 'Firefox'])
    expect(targets.map(({ target }) => target)).toEqual([
      { browser: 'chrome', private: false },
      { browser: 'firefox', private: false },
    ])
  })
})
