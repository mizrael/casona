import { createSSRApp, h } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { afterEach, describe, expect, it } from 'vitest'
import TrustRow from './components/TrustRow.vue'
import { setLang, t } from './i18n'
import { ageDays, installError, shortDigest, sourceHost, stages, type FlowView } from './installer'

describe('installer helpers', () => {
  it('shows only the host of the effective source', () => {
    expect(sourceHost('https://raw.example.com:8443/acme/hello/compose.yml')).toBe('raw.example.com:8443')
    expect(sourceHost(null)).toBe('')
  })

  it('shortens the digest to twelve hex characters', () => {
    expect(shortDigest(`sha256:${'ab'.repeat(32)}`)).toBe('sha256:abababababab')
  })

  it('counts database age in whole days and ignores bad dates', () => {
    const now = Date.parse('2026-12-17T12:00:00Z')
    expect(ageDays('2026-12-09T00:00:00Z', now)).toBe(8)
    expect(ageDays('2026-12-18T00:00:00Z', now)).toBe(0)
    expect(ageDays('soon', now)).toBeNull()
    expect(ageDays(null, now)).toBeNull()
  })

  it('maps server codes to messages and unknown ones to a generic error', () => {
    expect(installError({ error: 'has_connections' })).toBe('Remove the connections of this integration first')
    expect(installError('not_pinned')).toBe('The image must be pinned by digest')
    expect(installError({ error: '<script>' })).toBe('Error')
    expect(installError(undefined)).toBe('Error')
  })
})

describe('trust rows', () => {
  afterEach(() => setLang('en'))

  const text = async (key: 'install.trustSite' | 'install.trustAuthor', value: string) =>
    (await renderToString(createSSRApp({ render: () => h(TrustRow, { icon: 'globe', label: t(key), value, on: false }) })))
      .replace(/<[^>]+>/g, '')
      .replace(/&nbsp;/g, ' ')

  it('keeps a space between the question and the name in both languages', async () => {
    expect(await text('install.trustSite', 'httpbin.org')).toBe('I trust this website: httpbin.org')
    expect(await text('install.trustAuthor', 'mizrael')).toBe('I trust this author: mizrael')
    setLang('it')
    expect(await text('install.trustSite', 'httpbin.org')).toBe('Mi fido di questo sito: httpbin.org')
    expect(await text('install.trustAuthor', 'mizrael')).toBe('Mi fido di questo autore: mizrael')
  })
})

describe('stages', () => {
  const at = (status: Partial<FlowView>) => stages({ flow: 'f', id: 'demo', kind: 'install', ...status } as FlowView).map((s) => [s.mark, s.percent])

  it('marks finished, running and waiting stages and shows the download percentage only while downloading', () => {
    expect(at({ status: 'preparing', stage: 'download', percent: 43 })).toEqual([['run', 43], ['wait', null], ['wait', null]])
    expect(at({ status: 'preparing', stage: 'scan', percent: null })).toEqual([['ok', null], ['run', null], ['wait', null]])
    expect(at({ status: 'installing' })).toEqual([['ok', null], ['ok', null], ['run', null]])
  })
})
