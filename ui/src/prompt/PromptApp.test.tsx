import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { chrome, config, firefox, firefoxWithProfiles, foxWork, work } from '../test/fixtures'
import { targetKey } from '../targets'
import { PromptApp } from './PromptApp'

const api = vi.hoisted(() => ({
  listBrowsers: vi.fn(), getConfig: vi.fn(), getPromptUrl: vi.fn(), getPlatformCaps: vi.fn(),
  promptChoose: vi.fn(), promptCancel: vi.fn(),
  getIcon: vi.fn(),
}))
vi.mock('../api', () => api)

const tauriEvent = vi.hoisted(() => ({ listen: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => tauriEvent)

const tauriWindow = vi.hoisted(() => ({
  currentMonitor: vi.fn(), setSize: vi.fn(), center: vi.fn(),
}))
vi.mock('@tauri-apps/api/window', () => ({
  currentMonitor: tauriWindow.currentMonitor,
  getCurrentWindow: () => ({ setSize: tauriWindow.setSize, center: tauriWindow.center }),
  LogicalSize: class {
    width: number
    height: number
    constructor(width: number, height: number) { this.width = width; this.height = height }
  },
}))

/** Invokes the handler the component registered for `event`, as the
 * backend's real emit would. */
function emit(event: string, payload: unknown) {
  const handler = tauriEvent.listen.mock.calls.find(([name]) => name === event)?.[1] as
    | ((event: { payload: unknown }) => void)
    | undefined
  handler?.({ payload })
}

beforeEach(() => {
  vi.clearAllMocks()
  tauriEvent.listen.mockResolvedValue(() => {})
  api.listBrowsers.mockResolvedValue([chrome, firefox])
  api.getConfig.mockResolvedValue({ ...config, shown_browsers: [targetKey(work)] })
  api.getPromptUrl.mockResolvedValue('https://meet.google.com/abc')
  api.getPlatformCaps.mockResolvedValue({ source_app_rules: false, restrict_profile_private: false })
  api.promptChoose.mockResolvedValue(undefined)
  api.promptCancel.mockResolvedValue(undefined)
  api.getIcon.mockResolvedValue(null)
  tauriWindow.currentMonitor.mockResolvedValue({ workArea: { size: { height: 1000 } }, scaleFactor: 1 })
  tauriWindow.setSize.mockResolvedValue(undefined)
  tauriWindow.center.mockResolvedValue(undefined)
  vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockImplementation(function (this: HTMLElement) {
    if (this.matches('.prompt-choices')) return this.children.length * 60
    if (this.matches('.prompt')) return 240 + this.querySelectorAll('.prompt-choices li').length * 60
    return 0
  })
})

describe('PromptApp', () => {
  it('shows a local filename and path while retaining the full URL for accessibility', async () => {
    const fileUrl = 'file:///tmp/Ti%E1%BA%BFng%20Vi%E1%BB%87t%20%23.html'
    api.getPromptUrl.mockResolvedValue(fileUrl)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome — Work/ })
    expect(document.querySelector('.prompt-host')).toHaveTextContent('Tiếng Việt #.html')
    expect(document.querySelector('.prompt-url')).toHaveTextContent('/tmp/Tiếng Việt #.html')
    expect(document.querySelector('.prompt-host')).toHaveAttribute('title', fileUrl)
    expect([...document.querySelectorAll('.prompt-incoming .sr-only')].map((element) => element.textContent)).toEqual([`Full link: ${fileUrl}`])
    fireEvent.click(screen.getByRole('button', { name: 'Show full link' }))
    expect(document.querySelector('.prompt-url')).toHaveTextContent(fileUrl)
  })
  it('isolates a deceptive local filename and shows its controls as encoded bytes', async () => {
    const fileUrl = 'file:///tmp/report%E2%80%AEflh.html'
    api.getPromptUrl.mockResolvedValue(fileUrl)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome — Work/ })
    expect(document.querySelector('.prompt-host bdi')).toHaveAttribute('dir', 'auto')
    expect(document.querySelector('.prompt-host bdi')).toHaveTextContent('report%E2%80%AEflh.html')
    expect(document.querySelector('.prompt-url bdi')).toHaveAttribute('dir', 'auto')
    expect(document.querySelector('.prompt-url bdi')).toHaveTextContent('/tmp/report%E2%80%AEflh.html')
    expect(document.querySelector('.prompt-host')).toHaveAttribute('title', fileUrl)
  })
  it('collapses a long link, exposes the full URL, and remeasures on Space toggles', async () => {
    const longUrl = `https://tenant.sharepoint.com/:x:/s/SmartDev-Sales/${'a'.repeat(90)}055Ndkg?${Array.from({ length: 14 }, (_, index) => `p${index}=value`).join('&')}#section`
    api.getPromptUrl.mockResolvedValue(longUrl)
    vi.spyOn(HTMLElement.prototype, 'scrollHeight', 'get').mockImplementation(function (this: HTMLElement) {
      if (this.matches('.prompt-choices')) return this.children.length * 60
      if (this.matches('.prompt')) return 240 + this.querySelectorAll('.prompt-choices li').length * 60 + (this.querySelector('.prompt-link-toggle[aria-expanded=true]') ? 120 : 0)
      return 0
    })
    render(<PromptApp />)
    const choice = await screen.findByRole('button', { name: /Google Chrome — Work/ })
    const toggle = screen.getByRole('button', { name: 'Show full link' })
    expect(document.querySelector('.prompt-host')).toHaveTextContent('tenant.sharepoint.com')
    expect(document.querySelectorAll('.prompt-host wbr')).toHaveLength(2)
    expect(document.querySelector('.prompt-url')).toHaveAttribute('title', longUrl)
    expect(document.querySelector('.prompt-url > span[aria-hidden=true]')).toHaveTextContent(/….*\+14 params · # fragment/)
    expect([...document.querySelectorAll('.prompt-incoming .sr-only')].map((element) => element.textContent)).toEqual([`Full link: ${longUrl}`])
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await waitFor(() => expect(tauriWindow.setSize).toHaveBeenCalledWith({ width: 420, height: 300 }))

    choice.focus()
    const space = new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true })
    act(() => { choice.dispatchEvent(space) })
    expect(space.defaultPrevented).toBe(true)
    expect(api.promptChoose).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Hide full link' })).toHaveAttribute('aria-expanded', 'true')
    expect(document.querySelector('.prompt-url > span[aria-hidden=true]')).toHaveTextContent(longUrl)
    await waitFor(() => expect(tauriWindow.setSize).toHaveBeenCalledWith({ width: 420, height: 420 }))

    fireEvent.keyDown(choice, { key: ' ', repeat: true })
    expect(screen.getByRole('button', { name: 'Hide full link' })).toBeInTheDocument()
    fireEvent.keyDown(choice, { key: ' ' })
    expect(screen.getByRole('button', { name: 'Show full link' })).toBeInTheDocument()
    expect(api.promptChoose).not.toHaveBeenCalled()
    await waitFor(() => expect(tauriWindow.setSize.mock.calls.at(-1)?.[0]).toEqual({ width: 420, height: 300 }))
  })

  it('ignores modified Space, toggles by click without choosing, and resets on a new URL', async () => {
    const longUrl = `https://example.com/${'a'.repeat(90)}?a=1`
    api.getPromptUrl.mockResolvedValue(longUrl)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome — Work/ })

    for (const modifier of ['shiftKey', 'ctrlKey', 'altKey', 'metaKey'] as const) {
      fireEvent.keyDown(document, { key: ' ', [modifier]: true })
      expect(screen.getByRole('button', { name: 'Show full link' })).toHaveAttribute('aria-expanded', 'false')
    }
    fireEvent.click(screen.getByRole('button', { name: 'Show full link' }))
    expect(screen.getByRole('button', { name: 'Hide full link' })).toHaveAttribute('aria-expanded', 'true')
    expect(api.promptChoose).not.toHaveBeenCalled()

    emit('prompt-url-changed', 'https://example.com/next?b=2')
    await screen.findByText('/next')
    expect(screen.getByRole('button', { name: 'Show full link' })).toHaveAttribute('aria-expanded', 'false')
    expect(document.querySelector('.prompt-url > span[aria-hidden=true]')).toHaveTextContent('+1 param')
  })

  it('announces the full URL exactly once when expanded, invalid, or pathless', async () => {
    const longUrl = 'https://example.com/path?a=1'
    api.getPromptUrl.mockResolvedValue(longUrl)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome — Work/ })
    const announcements = () => [...document.querySelectorAll('.prompt-incoming .sr-only')].map((element) => element.textContent)
    expect(announcements()).toEqual([`Full link: ${longUrl}`])
    expect(screen.getAllByRole('paragraph', { name: longUrl })).toHaveLength(1)

    fireEvent.click(screen.getByRole('button', { name: 'Show full link' }))
    expect(announcements()).toEqual([`Full link: ${longUrl}`])
    expect(screen.getAllByRole('paragraph', { name: longUrl })).toHaveLength(1)

    act(() => emit('prompt-url-changed', 'not a URL'))
    expect(announcements()).toEqual(['Full link: not a URL'])
    expect(screen.getAllByRole('paragraph', { name: 'not a URL' })).toHaveLength(1)
    expect(document.querySelector('.prompt-host')).toHaveClass('prompt-host--invalid')

    act(() => emit('prompt-url-changed', 'https://example.com/'))
    expect(announcements()).toEqual(['Full link: https://example.com/'])
    expect(screen.getAllByRole('paragraph', { name: 'https://example.com/' })).toHaveLength(1)
    expect(document.querySelector('.prompt-url')).not.toBeInTheDocument()
  })

  it('resizes after targets load and after a prompt URL refresh', async () => {
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome — Work/ })
    await waitFor(() => expect(tauriWindow.setSize).toHaveBeenCalledWith({ width: 420, height: 300 }))
    const initialCalls = tauriWindow.setSize.mock.calls.length

    api.getConfig.mockResolvedValue(config)
    emit('prompt-url-changed', 'https://example.com/next')
    await screen.findByRole('button', { name: /Firefox \(Private\)/ })
    await waitFor(() => expect(tauriWindow.setSize).toHaveBeenCalledWith({ width: 420, height: 600 }))
    expect(tauriWindow.setSize.mock.calls.length).toBeGreaterThan(initialCalls)
    await waitFor(() => expect(tauriWindow.center).toHaveBeenCalled())
  })

  it('shows the pending URL and chooses a shown target with 1 immediately', async () => {
    render(<PromptApp />)
    // Wait for the choice button itself (not just the URL text) so the
    // async load has fully landed before the keydown fires below —
    // otherwise the keydown can race ahead of `choices` being set.
    await screen.findByRole('button', { name: /Google Chrome — Work/ })
    expect(screen.getByText('/abc')).toBeInTheDocument()
    expect(screen.queryByText('Firefox')).not.toBeInTheDocument()
    fireEvent.keyDown(document, { key: '1' })
    await waitFor(() => expect(api.promptChoose).toHaveBeenCalledWith(work))
  })

  it('shows a Firefox profile by name and opens its private variant', async () => {
    api.listBrowsers.mockResolvedValue([firefoxWithProfiles])
    api.getConfig.mockResolvedValue({ ...config, shown_browsers: [targetKey({ ...foxWork, private: true })] })
    render(<PromptApp />)
    const choice = await screen.findByRole('button', { name: /Firefox — Fox Work \(Private\)/ })
    expect(choice).not.toHaveTextContent('/profiles/')
    fireEvent.click(choice)
    await waitFor(() => expect(api.promptChoose).toHaveBeenCalledWith({ ...foxWork, private: true }))
  })

  it('re-syncs the pending URL and resets selection when prompt-url-changed fires', async () => {
    api.getConfig.mockResolvedValue(config)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Firefox \(Private\)/ })

    // Move the selection away from the first choice before the event
    // arrives, so resetting to 0 is actually observable.
    fireEvent.keyDown(document, { key: 'ArrowDown' })
    fireEvent.keyDown(document, { key: 'ArrowDown' })
    await waitFor(() => expect(document.querySelectorAll('.prompt-choices button')[2]).toHaveClass('selected'))

    expect(tauriEvent.listen).toHaveBeenCalledWith('prompt-url-changed', expect.any(Function))
    emit('prompt-url-changed', 'https://example.com/new')

    await screen.findByText('/new')
    expect(document.querySelector('.prompt-url')).toHaveAttribute('title', 'https://example.com/new')
    await waitFor(() => expect(document.querySelectorAll('.prompt-choices button')[0]).toHaveClass('selected'))

    fireEvent.keyDown(document, { key: 'Enter' })
    await waitFor(() => expect(api.promptChoose).toHaveBeenCalledWith({ browser: 'chrome', private: false }))
  })

  it('does not let a stale initial getPromptUrl() overwrite a newer prompt-url-changed URL', async () => {
    let resolveInitialUrl: ((value: string | null) => void) | undefined
    api.getPromptUrl.mockImplementation(
      () => new Promise<string | null>((resolve) => { resolveInitialUrl = resolve }),
    )
    api.getConfig.mockResolvedValue(config)

    render(<PromptApp />)

    // The event fires while the initial getPromptUrl() call is still
    // pending.
    emit('prompt-url-changed', 'https://example.com/new')
    await screen.findByText('/new')

    // The initial load now resolves with a different, stale URL.
    resolveInitialUrl?.('https://meet.google.com/abc')

    // Wait for that load's `.then` to actually run (it also sets the
    // target list, so a target button appearing proves it ran) before
    // asserting the stale URL never took over.
    await screen.findByRole('button', { name: /Firefox \(Private\)/ })
    expect(document.querySelector('.prompt-url')).toHaveAttribute('title', 'https://example.com/new')
  })

  it('ignores a stale target refresh that resolves after a newer one', async () => {
    let resolveInitialConfig: ((value: typeof config) => void) | undefined
    let resolveInitialBrowsers: ((value: (typeof firefox)[]) => void) | undefined
    let initialConfig: Promise<typeof config> | undefined
    let initialBrowsers: Promise<(typeof firefox)[]> | undefined
    api.getConfig
      .mockImplementationOnce(() => (initialConfig = new Promise((resolve) => { resolveInitialConfig = resolve })))
      .mockResolvedValueOnce({ ...config, shown_browsers: [] })
    api.listBrowsers
      .mockImplementationOnce(() => (initialBrowsers = new Promise((resolve) => { resolveInitialBrowsers = resolve })))
      .mockResolvedValueOnce([firefox])

    render(<PromptApp />)
    await screen.findByText('/abc')

    // The event triggers a second, newer refresh that resolves right away.
    // (Exact text match: "Firefox" must not also match "Firefox (Private)".)
    emit('prompt-url-changed', 'https://example.com/new')
    await screen.findByText('Firefox')
    expect(screen.queryByText('Google Chrome')).not.toBeInTheDocument()

    // The initial (older) refresh now resolves after the newer one already
    // landed; it must not overwrite the newer targets with its own.
    await act(async () => {
      resolveInitialConfig?.({ ...config, shown_browsers: [] })
      resolveInitialBrowsers?.([chrome])
      await Promise.all([initialConfig, initialBrowsers])
    })

    expect(screen.getByText('Firefox')).toBeInTheDocument()
    expect(screen.queryByText('Google Chrome')).not.toBeInTheDocument()
  })

  it('uses arrows and Enter to choose, and mouse click chooses', async () => {
    api.getConfig.mockResolvedValue(config)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Firefox \(Private\)/ })
    fireEvent.keyDown(document, { key: 'ArrowDown' })
    fireEvent.keyDown(document, { key: 'Enter' })
    await waitFor(() => expect(api.promptChoose).toHaveBeenCalledWith({ browser: 'chrome', private: true }))
    fireEvent.click(screen.getByRole('button', { name: /Firefox \(Private\)/ }))
    await waitFor(() => expect(api.promptChoose).toHaveBeenCalledWith({ browser: 'firefox', private: true }))
  })

  it('supports number 9', async () => {
    api.listBrowsers.mockResolvedValue([
      ...Array.from({ length: 8 }, (_, index) => ({ ...firefox, id: `browser-${index}`, display_name: `Browser ${index}` })),
      firefox,
    ])
    api.getConfig.mockResolvedValue(config)
    render(<PromptApp />)
    await screen.findByRole('button', { name: /9 Browser 4/ })
    fireEvent.keyDown(document, { key: '9' })
    await waitFor(() => expect(api.promptChoose).toHaveBeenCalledWith({ browser: 'browser-4', private: false }))
  })

  it('cancels with Escape', async () => {
    render(<PromptApp />)
    await screen.findByText('/abc')
    fireEvent.keyDown(document, { key: 'Escape' })
    await waitFor(() => expect(api.promptCancel).toHaveBeenCalledOnce())
  })

  it('handles a missing pending URL without choosing', async () => {
    api.getPromptUrl.mockResolvedValue(null)
    render(<PromptApp />)
    expect(await screen.findByText('No link is waiting to be opened.')).toBeInTheDocument()
    fireEvent.keyDown(document, { key: '1' })
    expect(api.promptChoose).not.toHaveBeenCalled()
  })

  it('shows host, URL title, keyboard hints, icons, and placeholders', async () => {
    api.listBrowsers.mockResolvedValue([{ ...chrome, icon: 'chrome-icon' }, { ...firefox, icon: 'missing' }])
    api.getConfig.mockResolvedValue(config)
    api.getIcon.mockImplementation((icon: string) => Promise.resolve(icon === 'chrome-icon' ? 'data:image/png;base64,aGVsbG8=' : null))
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Firefox \(Private\)/ })
    expect(document.querySelector('.prompt-host > span[aria-hidden=true]')).toHaveTextContent('meet.google.com')
    expect(document.querySelector('.prompt-url')).toHaveAttribute('title', 'https://meet.google.com/abc')
    expect(screen.getByText('1–9 open')).toBeInTheDocument()
    expect(screen.getByText('space full link')).toBeInTheDocument()
    await waitFor(() => expect(document.querySelectorAll('.prompt img.browser-icon')).toHaveLength(4))
    expect(document.querySelectorAll('.prompt .browser-icon-placeholder')).toHaveLength(2)
    expect(api.getIcon).toHaveBeenCalledTimes(2)
  })

  it('renders the rounded card as the sole mounted element, so nothing outside it can add to the measured height', async () => {
    const { container } = render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome — Work/ })
    // The window is sized from this element's own scrollHeight (see the
    // useLayoutEffect above); a wrapper sibling or extra ancestor here
    // would silently throw that measurement off by its own height, and
    // since the window is now transparent with the card's own rounded
    // corners/outline, it would also show as a visible gap past the card.
    expect(container.children).toHaveLength(1)
    expect(container.firstElementChild).toHaveClass('prompt')
  })

  it('omits profile and private choices on a Mac App Store build', async () => {
    api.getPlatformCaps.mockResolvedValue({ source_app_rules: false, restrict_profile_private: true })
    api.getConfig.mockResolvedValue({ ...config, shown_browsers: [] })
    render(<PromptApp />)
    await screen.findByRole('button', { name: /Google Chrome/ })
    expect(screen.queryByRole('button', { name: /Work/ })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Private/ })).not.toBeInTheDocument()
    expect(document.querySelectorAll('.prompt-choices button')).toHaveLength(2)
  })
})
