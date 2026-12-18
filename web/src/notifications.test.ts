import { describe, expect, it } from 'vitest'
import { setLang } from './i18n'
import { ago, noticeText, type Notification } from './notifications'

const base: Notification = { id: 1, source: 'tapo', level: 'warning', audience: 'all', changed: 0 }

describe('notification text', () => {
  it('uses the reader language for plugin titles, else English', () => {
    const n = { ...base, title: { en: 'Battery low', it: 'Batteria scarica' } }
    expect(noticeText(n, 'it')).toBe('Batteria scarica')
    expect(noticeText(n, 'en')).toBe('Battery low')
    expect(noticeText({ ...base, title: { en: 'Battery low' } }, 'it')).toBe('Battery low')
  })

  it('translates core codes and hides unknown ones', () => {
    setLang('it')
    const core = { ...base, source: 'core', code: 'install_review', args: { id: 'clock_demo' } }
    expect(noticeText(core, 'it')).toBe('Clock_demo da verificare')
    expect(noticeText({ ...core, code: 'later' }, 'it')).toBe('Notifica')
    setLang('en')
  })

  it('says how long ago in minutes, hours, yesterday, then a date', () => {
    const hour = 3_600_000
    expect(ago(0, 10_000, 'en')).toBe('1 min')
    expect(ago(0, 3 * hour, 'en')).toBe('3 h')
    expect(ago(0, 30 * hour, 'en')).toBe('Yesterday')
    expect(ago(Date.UTC(2026, 11, 1, 12), Date.UTC(2026, 11, 9, 12), 'en')).toBe('Dec 1')
  })
})
