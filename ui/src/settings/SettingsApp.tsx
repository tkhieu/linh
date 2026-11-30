import { useEffect, useMemo, useRef, useState } from 'react'
import { getConfig, getPlatformCaps, isDefaultBrowser, listBrowsers, listPresets, saveConfig, setDefaultBrowser } from '../api'
import type { Browser, Config, OpenIn, PlatformCaps, Preset, Rule, Target } from '../api'
import { BrowserIcon } from '../BrowserIcon'
import { deriveTargets, isAppTarget, parseTargetKey, targetKey, unavailableTargetLabel, visibleTargets } from '../targets'
import type { BrowserTarget } from '../targets'
import { parseTraceUrl, resolveAppTarget, traceRoute } from '../routing'
import type { AppAvailability, AppDecision, Trace } from '../routing'
import { UpdatesTab } from './UpdatesTab'

interface RuleDraft {
  index: number | null
  name: string
  patterns: string
  sourceApps: string
  openIn: string
  fallback: string
  preset?: Rule['preset']
}

const emptyDraft: RuleDraft = { index: null, name: '', patterns: '', sourceApps: '', openIn: 'prompt', fallback: '' }

/** How long "Settings saved." stays fully visible before it starts fading. */
const SAVE_STATUS_VISIBLE_MS = 4000
/** Fade-out duration, matched by the CSS transition on `.save-status`. */
const SAVE_STATUS_FADE_MS = 500

function lines(value: string): string[] {
  return value.split('\n').map((line) => line.trim()).filter(Boolean)
}

function errorMessage(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason)
}

/** Like `Promise.allSettled`'s per-item result, for a promise that's
 * awaited on its own rather than passed to `allSettled` directly — so it
 * can be started now and settled (without throwing) at a later await. */
function settled<T>(promise: Promise<T>): Promise<PromiseSettledResult<T>> {
  return promise.then(
    (value): PromiseFulfilledResult<T> => ({ status: 'fulfilled', value }),
    (reason): PromiseRejectedResult => ({ status: 'rejected', reason }),
  )
}

function targetOptions(targets: BrowserTarget[]) {
  return targets.map(({ key, label }) => <option key={key} value={key}>{label}</option>)
}

function presetId(id: string): Rule['preset'] {
  return id === 'meet' || id === 'teams' || id === 'slack' || id === 'zoom' ? id : undefined
}

function pad2(n: number): string {
  return String(n).padStart(2, '0')
}

function appLabel(app: 'teams' | 'zoom'): string {
  return app === 'teams' ? 'Teams' : 'Zoom'
}

type InstalledApps = Record<'teams' | 'zoom', AppAvailability>

/** Whether `listPresets()` (the source of `app_installed`) has settled
 * yet — while it's loading, or if it failed, availability is 'unknown',
 * never guessed as installed or missing. */
type PresetsStatus = 'loading' | 'loaded' | 'error'

function targetLabel(target: Target, targets: BrowserTarget[]): string {
  return targets.find(({ key }) => key === targetKey(target))?.label ?? unavailableTargetLabel(target, targets)
}

function staleTargetLabel(key: string, targets: BrowserTarget[]): string {
  const target = parseTargetKey(key)
  return target ? unavailableTargetLabel(target, targets) : 'Unavailable target'
}

function appDecisionReasonText(app: 'teams' | 'zoom', reason: NonNullable<AppDecision['reason']>): string {
  return reason === 'app-not-installed' ? `${appLabel(app)} app not installed` : 'link not a Zoom meeting'
}

/** The note to show for an app destination whose availability isn't
 * known yet — never presented as if it were the real answer. */
function uncertainAvailabilityNote(presetsStatus: PresetsStatus): string {
  return presetsStatus === 'error' ? 'app availability unknown' : 'checking…'
}

/** Mirrors the real routing decision's destination for display — including
 * falling back exactly like src-tauri/src/routing.rs::plan_app_open does
 * when an app target isn't actually installed — so a rule's "Departs to"
 * never disagrees with what it actually does. `url` is `null` here (the
 * static Routes table isn't about any one link), which only affects Zoom:
 * its per-link convertibility check is skipped, the same way there is
 * nothing to check it against. While availability is still `'unknown'`
 * (`listPresets()` hasn't resolved, or failed), this shows the app itself
 * with a neutral note rather than guessing the fallback as the answer —
 * except a non-convertible Zoom link, which falls back regardless, since
 * that part is a fact about the URL, not about availability. */
function destinationLabel(
  openIn: OpenIn, targets: BrowserTarget[], primary: Target, installed: InstalledApps, presetsStatus: PresetsStatus,
): { label: string; reason?: string } {
  if (openIn === 'prompt') return { label: 'Ask (picker)' }
  if (isAppTarget(openIn)) {
    const resolution = resolveAppTarget(openIn, null, primary, installed[openIn.app])
    if (resolution.launch === true) return { label: appLabel(openIn.app) }
    if (resolution.launch === 'unknown') return { label: appLabel(openIn.app), reason: uncertainAvailabilityNote(presetsStatus) }
    return { label: targetLabel(resolution.fallback, targets), reason: appDecisionReasonText(openIn.app, resolution.reason!) }
  }
  return { label: targetLabel(openIn, targets) }
}

function CheckIcon() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true"><path fill="currentColor" d="M13.5 4.5 6 12 2.5 8.5l1-1L6 10l6.5-6.5z" /></svg>
  )
}

export function SettingsApp() {
  const isWindows = navigator.userAgent.includes('Windows')
  const platformName = navigator.userAgent.includes('Mac') ? 'macOS' : isWindows ? 'Windows' : 'Linux'
  const [config, setConfig] = useState<Config | null>(null)
  const [browsers, setBrowsers] = useState<Browser[]>([])
  const [caps, setCaps] = useState<PlatformCaps | null>(null)
  const [defaultBrowser, setIsDefault] = useState<boolean | null>(null)
  const [defaultMessage, setDefaultMessage] = useState('')
  const [error, setError] = useState('')
  const [saveStatus, setSaveStatus] = useState<'idle' | 'visible' | 'fading'>('idle')
  const saveStatusTimers = useRef<{ hide?: number; remove?: number }>({})
  /** False once the component has unmounted, so a save that resolves
   * afterward never updates state or schedules a confirmation timer. */
  const mountedRef = useRef(true)
  /** Bumped on every local edit, so a save that resolves after a later
   * edit can tell its own draft is stale and must not overwrite it. */
  const editGenerationRef = useRef(0)
  const [busy, setBusy] = useState(false)
  const [rescanning, setRescanning] = useState(false)
  const [draft, setDraft] = useState<RuleDraft | null>(null)
  const [section, setSection] = useState<'general' | 'browsers' | 'rules' | 'updates'>('general')
  const [presets, setPresets] = useState<Preset[]>([])
  const [presetsStatus, setPresetsStatus] = useState<PresetsStatus>('loading')
  const [presetMenu, setPresetMenu] = useState(false)
  const [traceInput, setTraceInput] = useState('')
  const targets = useMemo(() => deriveTargets(browsers, caps?.restrict_profile_private), [browsers, caps])

  /** Refreshes browsers/caps/default-browser status, plus `config` —
   * unless `editGenerationAtSave` is passed and a local edit has landed
   * since (the ref has moved on by the time every refresh call has
   * settled), in which case the fetched config is discarded so it can't
   * clobber that newer, unsaved draft. Each of the four calls is applied
   * independently (one rejecting never withholds the others), and any
   * rejection is reported back instead of being silently dropped.
   *
   * `getConfig()` isn't started until `listBrowsers()` has settled:
   * `refresh_browsers` on the backend migrates browser aliases into the
   * in-memory config before `get_config` reads it, so starting them
   * together could read config before that migration landed, applying
   * stale pre-migration browser IDs over a real "Settings saved." —
   * the same ordering the first load already relies on (`listBrowsers`
   * before `getConfig`, see the "loads config after browser refresh can
   * migrate aliases" test). `getPlatformCaps()`/`isDefaultBrowser()`
   * carry no such dependency, so they still run alongside `listBrowsers`. */
  async function reload(editGenerationAtSave?: number): Promise<{ applied: boolean; failure?: string }> {
    const browsersSettled = settled(listBrowsers())
    const capsSettled = settled(getPlatformCaps())
    const defaultSettled = settled(isDefaultBrowser())
    const browsersResult = await browsersSettled
    const configResult = await settled(getConfig())
    const [capsResult, defaultResult] = await Promise.all([capsSettled, defaultSettled])
    if (!mountedRef.current) return { applied: false }
    if (browsersResult.status === 'fulfilled') setBrowsers(browsersResult.value)
    if (capsResult.status === 'fulfilled') setCaps(capsResult.value)
    if (defaultResult.status === 'fulfilled') setIsDefault(defaultResult.value)
    if (browsersResult.status === 'rejected') return { applied: false, failure: errorMessage(browsersResult.reason) }
    if (capsResult.status === 'rejected') return { applied: false, failure: errorMessage(capsResult.reason) }
    if (defaultResult.status === 'rejected') return { applied: false, failure: errorMessage(defaultResult.reason) }
    if (configResult.status === 'rejected') return { applied: false, failure: errorMessage(configResult.reason) }
    if (editGenerationAtSave !== undefined && editGenerationAtSave !== editGenerationRef.current) return { applied: false }
    setConfig(configResult.value)
    return { applied: true }
  }

  useEffect(() => {
    mountedRef.current = true
    return () => { mountedRef.current = false }
  }, [])

  useEffect(() => {
    let mounted = true
    Promise.all([listBrowsers(), getPlatformCaps(), isDefaultBrowser()])
      .then(async ([nextBrowsers, nextCaps, isDefault]) => {
        const nextConfig = await getConfig()
        if (!mounted) return
        setConfig(nextConfig)
        setBrowsers(nextBrowsers)
        setCaps(nextCaps)
        setIsDefault(isDefault)
      })
      .catch((reason: unknown) => { if (mounted) setError(errorMessage(reason)) })
    return () => { mounted = false }
  }, [])

  useEffect(() => {
    if (section !== 'rules') return
    let active = true
    setPresetsStatus('loading')
    listPresets().then((items) => {
      if (!active) return
      setPresets(items)
      setPresetsStatus('loaded')
    }).catch((reason: unknown) => {
      if (!active) return
      setError(errorMessage(reason))
      setPresetsStatus('error')
    })
    return () => { active = false }
  }, [section])

  function clearSaveStatusTimers() {
    if (saveStatusTimers.current.hide) window.clearTimeout(saveStatusTimers.current.hide)
    if (saveStatusTimers.current.remove) window.clearTimeout(saveStatusTimers.current.remove)
    saveStatusTimers.current = {}
  }

  useEffect(() => clearSaveStatusTimers, [])

  function showSaveStatus() {
    if (!mountedRef.current) return
    clearSaveStatusTimers()
    setSaveStatus('visible')
    const reduceMotion = typeof window.matchMedia === 'function'
      && window.matchMedia('(prefers-reduced-motion: reduce)').matches
    saveStatusTimers.current.hide = window.setTimeout(() => {
      if (!mountedRef.current) return
      if (reduceMotion) {
        setSaveStatus('idle')
        return
      }
      setSaveStatus('fading')
      saveStatusTimers.current.remove = window.setTimeout(() => {
        if (!mountedRef.current) return
        setSaveStatus('idle')
      }, SAVE_STATUS_FADE_MS)
    }, SAVE_STATUS_VISIBLE_MS)
  }

  function updateConfig(patch: Partial<Config>) {
    editGenerationRef.current += 1
    setConfig((current) => current ? { ...current, ...patch } : current)
    clearSaveStatusTimers()
    setSaveStatus('idle')
  }

  function updateRules(rules: Rule[]) {
    updateConfig({ rules })
  }

  function editRule(index: number) {
    if (!config) return
    const rule = config.rules[index]
    setDraft({
      index, name: rule.name, patterns: rule.match.join('\n'),
      sourceApps: rule.source_apps?.join('\n') ?? '',
      openIn: rule.open_in === 'prompt' ? 'prompt' : isAppTarget(rule.open_in) ? `app:${rule.open_in.app}` : targetKey(rule.open_in),
      fallback: isAppTarget(rule.open_in) && rule.open_in.fallback ? targetKey(rule.open_in.fallback) : '',
      preset: rule.preset,
    })
    setSection('rules')
  }

  function addPreset(preset: Preset) {
    const id = presetId(preset.id)
    if (!id) return
    const app = preset.app === 'teams' || preset.app === 'zoom' ? preset.app : null
    setDraft({
      ...emptyDraft, name: preset.name, patterns: preset.patterns.join('\n'), preset: id,
      openIn: app ? `app:${app}` : config?.primary ? targetKey(config.primary) : 'prompt',
      fallback: app && config?.primary ? targetKey(config.primary) : '',
    })
    setPresetMenu(false)
    setSection('rules')
  }

  function commitRule() {
    if (!config || !draft) return
    const name = draft.name.trim()
    const match = lines(draft.patterns)
    if (!name || match.length === 0) {
      setError('Enter a rule name and at least one URL pattern.')
      return
    }
    const previous = draft.index === null ? undefined : config.rules[draft.index]
    const previousTarget = previous?.open_in !== 'prompt' && previous?.open_in && !isAppTarget(previous.open_in)
      ? previous.open_in : undefined
    const selectedTarget = targets.find(({ key }) => key === draft.openIn)?.target
      ?? (targetKey(config.primary) === draft.openIn ? config.primary : undefined)
      ?? (previousTarget && targetKey(previousTarget) === draft.openIn ? previousTarget : undefined)
    const previousFallback = previous?.open_in !== 'prompt' && previous?.open_in && isAppTarget(previous.open_in)
      ? previous.open_in.fallback : undefined
    const fallback = targets.find(({ key }) => key === draft.fallback)?.target
      ?? (targetKey(config.primary) === draft.fallback ? config.primary : undefined)
      ?? (previousFallback && targetKey(previousFallback) === draft.fallback ? previousFallback : undefined)
    const openIn: OpenIn = draft.openIn === 'app:teams' || draft.openIn === 'app:zoom'
      ? { app: draft.openIn.slice(4) as 'teams' | 'zoom', ...(fallback ? { fallback } : {}) }
      : draft.openIn === 'prompt' ? 'prompt' : selectedTarget ?? 'prompt'
    const rule: Rule = { ...previous, name, match, open_in: openIn }
    if (draft.preset) rule.preset = draft.preset
    if (caps?.source_app_rules) {
      const sourceApps = lines(draft.sourceApps)
      if (sourceApps.length) rule.source_apps = sourceApps
      else delete rule.source_apps
    }
    const rules = [...config.rules]
    if (draft.index === null) rules.push(rule)
    else rules[draft.index] = rule
    updateRules(rules)
    setDraft(null)
    setError('')
  }

  function moveRule(index: number, offset: number) {
    if (!config) return
    const next = index + offset
    if (next < 0 || next >= config.rules.length) return
    const rules = [...config.rules]
    ;[rules[index], rules[next]] = [rules[next], rules[index]]
    updateRules(rules)
  }

  async function makeDefault() {
    setBusy(true)
    setError('')
    setDefaultMessage('')
    try {
      const openedSettings = await setDefaultBrowser()
      const isDefault = await isDefaultBrowser()
      setIsDefault(isDefault)
      if (isDefault) setDefaultMessage('Linh is your default browser.')
      else if (isWindows) setDefaultMessage('Windows Settings is open. Choose Linh for HTTP and HTTPS, then return here.')
      else if (openedSettings) setDefaultMessage('GNOME Default Apps is open. Choose Linh for HTTP and HTTPS, then return here.')
      else if (isDefault === null) setDefaultMessage('Default browser status is unknown. Check your system settings.')
      else setError('Linh is not the default browser yet. Check your system settings and try again.')
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setBusy(false)
    }
  }

  async function save() {
    if (!config || busy) return
    setBusy(true)
    setError('')
    clearSaveStatusTimers()
    setSaveStatus('idle')
    const editGenerationAtSave = editGenerationRef.current
    try {
      await saveConfig(config)
    } catch (reason) {
      if (mountedRef.current) setError(errorMessage(reason))
      if (mountedRef.current) setBusy(false)
      return
    }
    // The save itself already succeeded: a failure refreshing afterward
    // must never look like the save failed, so it gets its own message
    // instead of the plain save-error one `saveConfig` throwing uses.
    const { applied, failure } = await reload(editGenerationAtSave)
    if (!mountedRef.current) return
    if (failure) setError(`Settings saved, but refreshing failed: ${failure}`)
    else if (applied) showSaveStatus()
    setBusy(false)
  }

  /** Refreshes only the detected browsers/capabilities/default-browser
   * status — never `config`, so an in-progress unsaved edit (a changed
   * primary browser, a rule draft, a checked box) survives a rescan
   * untouched, to be saved (or not) on its own terms afterward. */
  async function rescan() {
    if (rescanning) return
    setRescanning(true)
    setError('')
    try {
      const [nextBrowsers, nextCaps, isDefault] = await Promise.all([
        listBrowsers(), getPlatformCaps(), isDefaultBrowser(),
      ])
      setBrowsers(nextBrowsers)
      setCaps(nextCaps)
      setIsDefault(isDefault)
    } catch (reason) {
      setError(errorMessage(reason))
    } finally {
      setRescanning(false)
    }
  }

  const primaryKey = config ? targetKey(config.primary) : ''
  const knownPrimary = targets.some(({ key }) => key === primaryKey)
  const openInKnown = draft?.openIn === 'prompt' || draft?.openIn.startsWith('app:') || targets.some(({ key }) => key === draft?.openIn)
  const fallbackKnown = !draft?.fallback || targets.some(({ key }) => key === draft.fallback)
  const appPreset = presets.find(({ app }) => app === draft?.openIn.slice(4))
  const staleShownBrowsers = config
    ? config.shown_browsers.filter((key) => !targets.some((target) => target.key === key))
    : []
  const primaryLabel = config ? targetLabel(config.primary, targets) : ''
  const visible = config ? visibleTargets(targets, config.shown_browsers) : []
  const appAvailability = (app: 'teams' | 'zoom'): AppAvailability => {
    if (presetsStatus !== 'loaded') return 'unknown'
    const preset = presets.find((item) => item.app === app)
    if (!preset) return 'unknown'
    return preset.app_installed ? 'installed' : 'missing'
  }
  const installedApps: InstalledApps = { teams: appAvailability('teams'), zoom: appAvailability('zoom') }

  return (
    <main className="settings">
      <div className="settings-topbar">
        <div className="settings-logo"><strong>LINH</strong><span>/ link dispatch</span></div>
        <nav className="settings-tabs" aria-label="Settings sections">
          {(['general', 'browsers', 'rules', 'updates'] as const).map((item) =>
            <button key={item} type="button" aria-current={section === item ? 'page' : undefined} onClick={() => setSection(item)}>
              {section === item && <span className="nav-pip" aria-hidden="true" />}
              {item[0].toUpperCase() + item.slice(1)}
            </button>)}
        </nav>
      </div>
      {defaultMessage && <p role="status" className="success" style={{ padding: '0 28px' }}>{defaultMessage}</p>}
      {error && <p role="alert" className="error" style={{ padding: '0 28px' }}>{error}</p>}
      {!config && !error && <p style={{ padding: '32px 28px' }}>Loading settings…</p>}
      {config && caps && <div className="settings-body">
        <div className="settings-board">
          {section === 'general' && defaultBrowser !== true && <section className="banner" aria-label="Default browser setup">
            <h2>Make Linh your default browser</h2>
            <p>{isWindows ? 'Open Windows Default Apps settings to choose Linh for HTTP and HTTPS.' : 'Let Linh receive links from other apps so it can apply your rules.'}</p>
            <button type="button" disabled={busy} onClick={() => void makeDefault()}>{isWindows ? 'Open Windows Default Apps settings' : 'Make Linh your default browser'}</button>
          </section>}
          {section === 'general' && <>
            <div className="settings-heading">
              <div><h2>Defaults</h2><p>What happens when a link matches no route.</p></div>
            </div>
            <div>
              <div className="settings-table-head"><span style={{ flex: '1 1 0' }}>Setting</span><span style={{ flex: '0 0 260px' }}>Value</span></div>
              <ul className="settings-rows">
                <li className="settings-row">
                  <div className="col-main"><label htmlFor="primary" className="primary" style={{ margin: 0 }}>Primary browser</label><p className="secondary" style={{ margin: 0 }}>Used when a link opens without asking.</p></div>
                  <div className="target-select" style={{ flex: '0 0 260px' }}>
                    <BrowserIcon icon={targets.find(({ key }) => key === primaryKey)?.icon} />
                    <select id="primary" value={primaryKey} onChange={(event) => {
                      const selected = targets.find(({ key }) => key === event.target.value)
                      if (selected) updateConfig({ primary: selected.target })
                    }}>
                      {!knownPrimary && <option value={primaryKey}>Current browser (not detected)</option>}
                      {targetOptions(targets)}
                    </select>
                  </div>
                </li>
                <li className="settings-row">
                  <div className="col-main"><label htmlFor="prompt-mode" className="primary" style={{ margin: 0 }}>Prompt mode</label><p className="secondary" style={{ margin: 0 }}>Always: unmatched links open the picker. Never: unmatched links open {primaryLabel}.</p></div>
                  <select id="prompt-mode" style={{ flex: '0 0 260px' }} value={config.prompt_mode} onChange={(event) => updateConfig({ prompt_mode: event.target.value as Config['prompt_mode'] })}>
                    <option value="never">Never</option>
                    <option value="always">Always</option>
                  </select>
                </li>
              </ul>
            </div>
            <p className="note hint">Linux has no modifier-key prompt mode.</p>
          </>}
          {section === 'browsers' && <>
            <div className="settings-heading">
              <div><h2>Targets</h2><p>Choose which browsers appear in the picker. None selected shows all.</p></div>
              <div className="rule-actions"><button type="button" className="secondary" disabled={rescanning} onClick={() => void rescan()}>Rescan</button></div>
            </div>
            {caps.restrict_profile_private && <p className="hint">Profiles and private windows aren't available in the Mac App Store version.</p>}
            <div>
              <div className="settings-table-head">
                <span className="col-no">No</span><span style={{ flex: '1 1 0' }}>Target</span><span className="col-private">Private</span><span className="col-pick">In picker</span>
              </div>
              <ul className="checklist settings-rows" aria-label="Shown browsers">
                {targets.map(({ key, label, icon, target }, index) => {
                  const supportsPrivate = !caps.restrict_profile_private && browsers.find((browser) => browser.id === target.browser)?.supports_private
                  const checked = config.shown_browsers.includes(key)
                  return (
                    <li key={key}>
                      <label className={`settings-row${checked ? ' selected' : ''}`}>
                        <span className="col-no">{pad2(index + 1)}</span>
                        <span className="col-name"><BrowserIcon icon={icon} />{label}</span>
                        <span className="col-private">{supportsPrivate ? 'available' : '—'}</span>
                        <span className="col-pick">
                          <input className="sr-only-input" type="checkbox" aria-label={`Show ${label}`} checked={checked} onChange={(event) => {
                            updateConfig({ shown_browsers: event.target.checked
                              ? [...config.shown_browsers, key]
                              : config.shown_browsers.filter((item) => item !== key) })
                          }} />
                          <span className={`check-box${checked ? ' checked' : ''}`} aria-hidden="true">{checked && <CheckIcon />}</span>
                        </span>
                      </label>
                    </li>
                  )
                })}
                {targets.length === 0 && <p>No browsers detected.</p>}
                {staleShownBrowsers.map((key) => <li key={key}>
                  <label className="settings-row selected">
                    <span className="col-no">—</span>
                    <span className="col-name">{staleTargetLabel(key, targets)}</span>
                    <span className="col-private">—</span>
                    <span className="col-pick">
                      <input className="sr-only-input" type="checkbox" aria-label={`Show ${staleTargetLabel(key, targets)}`} checked onChange={() => {
                        updateConfig({ shown_browsers: config.shown_browsers.filter((item) => item !== key) })
                      }} />
                      <span className="check-box checked" aria-hidden="true"><CheckIcon /></span>
                    </span>
                  </label>
                </li>)}
              </ul>
            </div>
          </>}
          {section === 'rules' && <>
            <div className="settings-heading">
              <div><h2>Routes</h2><p>Every link is checked against routes in order. First match departs.</p></div>
              <div className="rule-actions"><button type="button" className="secondary" aria-expanded={presetMenu} onClick={() => setPresetMenu(!presetMenu)}>Presets</button><button type="button" className="primary" onClick={() => setDraft({ ...emptyDraft })}>+ New route</button></div>
            </div>
            {presetMenu && <div className="preset-menu" role="menu" aria-label="Presets">{presets.map((preset) => <button type="button" role="menuitem" key={preset.id} onClick={() => addPreset(preset)}>{preset.name}</button>)}</div>}
            {!caps.source_app_rules && <p className="hint">Source app rules are unavailable on {platformName}. Existing source app values are kept when you save.</p>}
            <div>
              <div className="settings-table-head">
                <span className="col-no">No</span><span style={{ flex: '1 1 0' }}>Route / matches</span><span className="col-dest">Departs to</span>
              </div>
              <ol aria-label="Routes" className="settings-rows rules">
                {config.rules.map((rule, index) => <li key={index} className="settings-row">
                  <span className="col-no">{pad2(index + 1)}</span>
                  <div className="col-main">
                    <h3 className="primary" style={{ margin: 0, fontWeight: 500, fontSize: 14 }}>{rule.name}{rule.preset && <> <span className="preset-badge">{rule.preset}</span></>}</h3>
                    <p className="secondary" style={{ margin: 0 }}>{rule.match[0]}{rule.match.length > 1 && `  +${rule.match.length - 1}`}</p>
                  </div>
                  <span className="col-dest">{(() => {
                    const dest = destinationLabel(rule.open_in, targets, config.primary, installedApps, presetsStatus)
                    return <><span>{dest.label}</span>{dest.reason && <> · <span className="hint">{dest.reason}</span></>}</>
                  })()}</span>
                  <div className="rule-actions">
                    <button type="button" className="secondary" aria-label={`Move ${rule.name} up`} disabled={index === 0} onClick={() => moveRule(index, -1)}>↑</button>
                    <button type="button" className="secondary" aria-label={`Move ${rule.name} down`} disabled={index === config.rules.length - 1} onClick={() => moveRule(index, 1)}>↓</button>
                    <button type="button" className="secondary" aria-label={`Edit ${rule.name}`} onClick={() => editRule(index)}>Edit</button>
                    <button type="button" className="secondary" aria-label={`Delete ${rule.name}`} onClick={() => updateRules(config.rules.filter((_, i) => i !== index))}>Delete</button>
                  </div>
                </li>)}
                <li className="settings-row">
                  <span className="col-no">—</span>
                  <div className="col-main"><p className="primary" style={{ margin: 0 }}>No match</p><p className="secondary" style={{ margin: 0 }}>any other link</p></div>
                  <span className="col-dest">{config.prompt_mode === 'always' ? 'Ask (picker)' : destinationLabel(config.primary, targets, config.primary, installedApps, presetsStatus).label}</span>
                </li>
              </ol>
            </div>
            {draft && <div className="rule-editor">
              <h3>{draft.index === null ? 'Add rule' : 'Edit rule'}</h3>
              <label htmlFor="rule-name">Rule name</label>
              <input id="rule-name" value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} />
              <label htmlFor="rule-patterns">URL patterns</label>
              <textarea id="rule-patterns" rows={4} placeholder={'meet.google.com\n*.company.com'} value={draft.patterns} onChange={(event) => setDraft({ ...draft, patterns: event.target.value })} />
              {caps.source_app_rules && <><label htmlFor="source-apps">Source apps</label><textarea id="source-apps" rows={2} value={draft.sourceApps} onChange={(event) => setDraft({ ...draft, sourceApps: event.target.value })} /></>}
              {caps.restrict_profile_private && <p className="hint">Browser profiles and private windows aren't available in the Mac App Store version — existing profile/private rule targets still open, just as the plain browser window, with a one-time notice.</p>}
              <label htmlFor="rule-open-in">Open in</label>
              <div className="target-select"><BrowserIcon icon={targets.find(({ key }) => key === draft.openIn)?.icon} />
              <select id="rule-open-in" value={draft.openIn} onChange={(event) => setDraft({ ...draft, openIn: event.target.value })}>
                <option value="prompt">Prompt</option>
                <option value="app:teams">Teams app</option>
                <option value="app:zoom">Zoom app</option>
                {!openInKnown && <option value={draft.openIn}>Current target (not detected)</option>}
                {targetOptions(targets)}
              </select></div>
              {draft.openIn.startsWith('app:') && <>
                <p className="app-status">{appPreset
                  ? (appPreset.app_installed ? 'App installed' : 'App not found — links will open in the fallback browser')
                  : 'App availability unavailable'}</p>
                <label htmlFor="rule-fallback">Fallback browser</label>
                <div className="target-select"><BrowserIcon icon={targets.find(({ key }) => key === draft.fallback)?.icon} />
                  <select id="rule-fallback" value={draft.fallback} onChange={(event) => setDraft({ ...draft, fallback: event.target.value })}>
                    <option value="">Primary browser</option>
                    {!fallbackKnown && <option value={draft.fallback}>Current target (not detected)</option>}
                    {targetOptions(targets)}
                  </select>
                </div>
              </>}
              <div className="editor-actions"><button type="button" className="primary-action" onClick={commitRule}>Save rule</button><button type="button" className="secondary" onClick={() => setDraft(null)}>Cancel</button></div>
            </div>}
          </>}
          {section === 'updates' && <UpdatesTab
            checkAutomatically={config.check_for_updates}
            onCheckAutomaticallyChange={(value) => updateConfig({ check_for_updates: value })}
          />}
        </div>
        {section !== 'updates' && <SidePanel section={section} config={config} caps={caps} targets={targets} primaryLabel={primaryLabel} visible={visible}
          installedApps={installedApps} presetsStatus={presetsStatus} traceInput={traceInput} onTraceInputChange={setTraceInput} />
        }
      </div>}
      <footer className="settings-footer">{saveStatus !== 'idle' && <span role="status" className={saveStatus === 'fading' ? 'save-status save-status--fading' : 'save-status'}>Settings saved.</span>}<button type="button" className="primary-action" disabled={busy} onClick={() => void save()}>Save settings</button></footer>
    </main>
  )
}

interface SidePanelProps {
  section: 'general' | 'browsers' | 'rules'
  config: Config
  caps: PlatformCaps
  targets: BrowserTarget[]
  primaryLabel: string
  visible: BrowserTarget[]
  installedApps: InstalledApps
  presetsStatus: PresetsStatus
  traceInput: string
  onTraceInputChange: (value: string) => void
}

/** Every number here is derived live from `config`/`targets`/`caps` (the
 * same data the board already fetched) — never a static mock — so it can
 * never show a destination the real router wouldn't actually pick. */
function SidePanel({ section, config, caps, targets, primaryLabel, visible, installedApps, presetsStatus, traceInput, onTraceInputChange }: SidePanelProps) {
  if (section === 'general') {
    const keysShown = Math.min(visible.length, 9)
    const always = config.prompt_mode === 'always'
    return (
      <aside className="settings-side">
        <p className="eyebrow">Current behaviour</p>
        <div className="settings-side-flow">
          <div className="settings-side-step"><span className="step-no">01</span><span className="step-name">Link clicked</span><span className="step-tag">any app</span></div>
          <div className="settings-side-step"><span className="step-no">02</span><span className="step-name">Check routes</span><span className="step-tag">{config.rules.length} routes</span></div>
          <div className="settings-side-step"><span className="step-no">03</span><span className="step-name">No match</span><span className="step-tag">{always ? 'picker' : 'primary browser'}</span></div>
        </div>
        <div className="settings-side-spacer" />
        <div className="settings-side-result">
          <p className="eyebrow">Departs to</p>
          {always
            ? <><p className="value">Picker</p><p className="caption">{visible.length} targets shown · keys 1–{keysShown}</p></>
            : <><p className="value">{primaryLabel}</p><p className="caption">opens directly · no prompt</p></>}
        </div>
      </aside>
    )
  }

  if (section === 'browsers') {
    const keysShown = Math.min(visible.length, 9)
    return (
      <aside className="settings-side">
        <p className="eyebrow">Picker preview</p>
        <div className="settings-side-flow">
          {visible.map((target, index) => (
            <div className="settings-side-step" key={target.key}>
              <span className="step-no">{index + 1}</span><span className="step-name">{target.label}</span>
            </div>
          ))}
          {visible.length === 0 && <p className="settings-side-note">No targets shown.</p>}
        </div>
        <div className="settings-side-spacer" />
        <div className="settings-side-result">
          <p className="eyebrow">Shown</p>
          <p className="value">{visible.length} of {targets.length}</p>
          <p className="caption">keys 1–{keysShown} open directly</p>
        </div>
      </aside>
    )
  }

  const parsed = parseTraceUrl(traceInput)
  const trace: Trace | null = parsed ? traceRoute(config, caps, parsed.host, parsed.path) : null
  const display = trace && parsed ? resolveTraceDisplay(trace, parsed, targets, config.primary, installedApps, presetsStatus) : null

  return (
    <aside className="settings-side">
      <p className="eyebrow">Test a link</p>
      <div className="settings-side-input">
        <input
          aria-label="Test a link"
          placeholder="https://github.com/owner/repo"
          value={traceInput}
          onChange={(event) => onTraceInputChange(event.target.value)}
        />
      </div>
      {!trace && (
        <p className="settings-side-note">
          {!traceInput.trim() ? 'Enter a URL to see which route it takes.' : 'Not a routable link — only http:// and https:// links are routed.'}
        </p>
      )}
      {trace && display && <>
        <div className="settings-side-flow">
          {config.rules.length === 0 && <p className="settings-side-note">No routes defined.</p>}
          {trace.steps.map((step) => (
            <div className={`settings-side-step${step.status === 'match' ? ' match' : ''}`} key={step.index}>
              <span className="step-no">{pad2(step.index + 1)}</span>
              <span className="step-name">{step.name}</span>
              <span className="step-tag">{step.status === 'match' ? 'match' : 'skip'}</span>
            </div>
          ))}
        </div>
        <div className="settings-side-spacer" />
        <div className="settings-side-result">
          <p className="eyebrow">Departs to</p>
          <p className="value">{display.value}</p>
          <p className="caption">{display.caption}</p>
        </div>
      </>}
    </aside>
  )
}

interface TraceDisplay {
  value: string
  caption: string
}

/** Turns a raw `Trace` into what the panel shows, resolving an
 * `open-app` decision the same way `plan_app_open` would actually
 * decide at launch time (app installed? link convertible for it?) so
 * this can never show "Teams"/"Zoom" for a link that would really fall
 * back to a browser. */
function resolveTraceDisplay(
  trace: Trace,
  parsed: { host: string; href: string },
  targets: BrowserTarget[],
  primary: Target,
  installedApps: InstalledApps,
  presetsStatus: PresetsStatus,
): TraceDisplay {
  const viaRoute = trace.matchedIndex !== null ? `via route ${pad2(trace.matchedIndex + 1)} · ${parsed.host}` : 'no match · primary browser'
  const d = trace.decision
  if (d.kind === 'prompt-always') return { value: 'Picker', caption: 'no match · prompt mode: always' }
  if (d.kind === 'prompt') return { value: 'Picker', caption: viaRoute }
  if (d.kind === 'open-app') {
    const resolution = resolveAppTarget(d.app, parsed.href, primary, installedApps[d.app.app])
    if (resolution.launch === true) return { value: appLabel(d.app.app), caption: viaRoute }
    if (resolution.launch === 'unknown') return { value: appLabel(d.app.app), caption: uncertainAvailabilityNote(presetsStatus) }
    return { value: targetLabel(resolution.fallback, targets), caption: appDecisionReasonText(d.app.app, resolution.reason!) }
  }
  return { value: targetLabel(d.target, targets), caption: viaRoute }
}
