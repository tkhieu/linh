import type { Browser, Config, Target } from '../api'

export const firefox: Browser = {
  id: 'firefox', display_name: 'Firefox', family: 'firefox',
  install: { native: { exec: 'firefox %u' } }, profiles: [], supports_private: true,
}

export const foxProfile: Browser['profiles'][number] = {
  id: 'firefox-path:/profiles/Work Space/🦊',
  kind: { kind: 'firefox_path', value: '/profiles/Work Space/🦊' },
  display_name: 'Fox Work',
}

export const firefoxWithProfiles: Browser = { ...firefox, profiles: [foxProfile] }

export const foxWork: Target = { browser: 'firefox', profile: foxProfile.id, private: false }

export const chrome: Browser = {
  id: 'chrome', display_name: 'Google Chrome', family: 'chromium',
  install: { native: { exec: 'google-chrome %u' } },
  profiles: [{ id: 'Profile 1', kind: { kind: 'chromium_dir', value: 'Profile 1' }, display_name: 'Work' }], supports_private: true,
}

export const work: Target = { browser: 'chrome', profile: 'Profile 1', private: false }

export const config: Config = {
  primary: { browser: 'firefox', private: false },
  prompt_mode: 'never', shown_browsers: [], rules: [], check_for_updates: true,
}
