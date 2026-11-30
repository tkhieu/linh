import type { AppTarget, Browser, BrowserProfile, OpenIn, Target } from './api'

export interface BrowserTarget {
  key: string
  label: string
  target: Target
  icon?: string
}

export function isAppTarget(openIn: OpenIn): openIn is AppTarget {
  return typeof openIn === 'object' && 'app' in openIn
}

/** Human-readable target identity used only by shown_browsers. */
export function targetKey(target: Target): string {
  return `${target.browser}${target.profile === undefined ? '' : `/${target.profile}`}${target.private ? '#private' : ''}`
}

export function parseTargetKey(key: string): Target | null {
  const privateSuffix = '#private'
  const isPrivate = key.endsWith(privateSuffix)
  const base = isPrivate ? key.slice(0, -privateSuffix.length) : key
  const profileAt = base.indexOf('/')
  if (!base || profileAt === 0 || profileAt === base.length - 1) return null
  if (profileAt === -1 && base.includes(privateSuffix)) return null
  return profileAt === -1
    ? { browser: base, private: isPrivate }
    : { browser: base.slice(0, profileAt), profile: base.slice(profileAt + 1), private: isPrivate }
}

function folderHint(profile: BrowserProfile): string {
  const parts = profile.kind.value.split(/[/\\]/).filter(Boolean)
  return parts.at(-1) ?? profile.id
}

function profileLabels(profiles: BrowserProfile[]): string[] {
  const names = profiles.map((profile) => profile.display_name)
  const counts = new Map<string, number>()
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1)
  const hinted = profiles.map((profile) => counts.get(profile.display_name) === 1
    ? profile.display_name
    : `${profile.display_name} (${folderHint(profile)})`)
  const seen = new Map<string, number>()
  return hinted.map((label) => {
    const occurrence = (seen.get(label) ?? 0) + 1
    seen.set(label, occurrence)
    return occurrence === 1 ? label : `${label} ${occurrence}`
  })
}

export function unavailableTargetLabel(target: Target, targets: BrowserTarget[]): string {
  const browserName = targets.find(({ target: entry }) => entry.browser === target.browser)?.label ?? target.browser
  const label = target.profile === undefined ? `${browserName} (unavailable)` : `${browserName} — Profile unavailable`
  return target.private ? `${label} (Private)` : label
}

/** `restrictProfilePrivate` is `caps.restrict_profile_private` (the Mac
 * App Store build): only the plain, no-profile, non-private variant of
 * each browser is offered when it's `true`, since the backend would
 * strip profile/private off anything else before launching anyway (see
 * `src-tauri/src/routing.rs::degrade_target`) — offering them here would
 * just be a picker option that silently does something other than what
 * it says. */
export function deriveTargets(browsers: Browser[], restrictProfilePrivate = false): BrowserTarget[] {
  const results: BrowserTarget[] = []
  const seen = new Set<string>()
  const add = (target: Target, label: string, icon?: string) => {
    const key = targetKey(target)
    if (!seen.has(key)) {
      seen.add(key)
      results.push({ key, label, target, icon })
    }
  }

  for (const browser of browsers) {
    const variants: { target: Target; label: string }[] = [{ target: { browser: browser.id, private: false }, label: browser.display_name }]
    if (!restrictProfilePrivate && (browser.family === 'chromium' || browser.family === 'firefox')) {
      const labels = profileLabels(browser.profiles)
      for (const [index, profile] of browser.profiles.entries()) {
        variants.push({
          target: { browser: browser.id, profile: profile.id, private: false },
          label: `${browser.display_name} — ${labels[index]}`,
        })
      }
    }
    for (const variant of variants) {
      add(variant.target, variant.label, browser.icon)
      if (!restrictProfilePrivate && browser.supports_private) {
        add({ ...variant.target, private: true }, `${variant.label} (Private)`, browser.icon)
      }
    }
  }
  return results
}

export function visibleTargets(targets: BrowserTarget[], shown: string[]): BrowserTarget[] {
  if (shown.length === 0) return targets
  const selected = new Set(shown.flatMap((key) => {
    const target = parseTargetKey(key)
    return target ? [targetKey(target)] : []
  }))
  const filtered = targets.filter(({ key }) => selected.has(key))
  // shown_browsers names only browsers that are no longer installed: show
  // every detected target rather than an empty picker.
  return filtered.length === 0 && targets.length > 0 ? targets : filtered
}
