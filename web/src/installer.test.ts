import { createSSRApp, h } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { afterEach, describe, expect, it } from 'vitest'
import TrustRow from './components/TrustRow.vue'
import { setLang, t } from './i18n'
import { ageDays, builtIn, httpsParts, installed, installError, shortDigest, sourceHost, stages, type FlowView } from './installer'
import IntegrationInfo from './views/IntegrationInfo.vue'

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

  const html = (key: 'install.trustSite' | 'install.trustAuthor', value: string) =>
    renderToString(createSSRApp({ render: () => h(TrustRow, { icon: 'globe', label: t(key), value, on: false }) }))

  it('keeps a space between the question and the name in both languages', async () => {
    expect(await html('install.trustSite', 'httpbin.org')).toContain('>I trust this website: <b>httpbin.org</b><')
    expect(await html('install.trustAuthor', 'mizrael')).toContain('>I trust this author: <b>mizrael</b><')
    setLang('it')
    expect(await html('install.trustSite', 'httpbin.org')).toContain('>Mi fido di questo sito: <b>httpbin.org</b><')
    expect(await html('install.trustAuthor', 'mizrael')).toContain('>Mi fido di questo autore: <b>mizrael</b><')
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

describe('https links', () => {
  it('keeps only plain https URLs and splits host from path', () => {
    expect(httpsParts('https://Bücher.example:8443/casona')).toEqual({ href: 'https://xn--bcher-kva.example:8443/casona', host: 'xn--bcher-kva.example:8443', path: '/casona' })
    expect(httpsParts('https://example.com')).toEqual({ href: 'https://example.com/', host: 'example.com', path: '' })
    for (const bad of ['http://example.com', 'javascript:alert(1)', 'https://u:p@example.com', 'https://example.com/?t=1', 'https://example.com/#x', 'nope', null]) {
      expect(httpsParts(bad)).toBeNull()
    }
  })
})

describe('integration info', () => {
  afterEach(() => {
    installed.value = null
    builtIn.value = new Set()
    setLang('en')
  })

  async function info() {
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/integrations/:id/info', name: 'integration-info', component: IntegrationInfo },
        { path: '/integrations/:id', name: 'integration', component: IntegrationInfo },
        { path: '/integrations/:id/uninstall', name: 'integration-uninstall', component: IntegrationInfo },
        { path: '/integrations', name: 'integrations', component: IntegrationInfo },
        { path: '/integrations/:id/setup', name: 'plugin-setup', component: IntegrationInfo },
      ],
    })
    await router.push('/integrations/acme/info')
    return renderToString(createSSRApp(IntegrationInfo).use(router))
  }

  const digest = `sha256:${'ab'.repeat(32)}`

  it('shows the verified install record with Uninstall', async () => {
    installed.value = new Map([['acme', { id: 'acme', digest, source: 'https://acme.example/casona/compose.yml', publisher: 'acme', repository: 'ghcr.io/acme/casona', installed_at: Date.UTC(2026, 11, 14) }]])
    const html = await info()
    expect(html).toContain('Installed from')
    expect(html).toMatch(/acme\.example<small class="src">\/casona\/compose\.yml/)
    expect(html).toContain('ghcr.io/acme/casona')
    expect(html).toContain('sha256:abababababab<')
    expect(html).toContain('Dec 14, 2026')
    expect(html).toContain('Uninstall')
    expect(html).not.toContain('href="https://acme.example')
    setLang('it')
    expect(await info()).toContain('Installata da')
  })

  it('shows only the digest when the install record does not match', async () => {
    installed.value = new Map([['acme', { id: 'acme', digest }]])
    const html = await info()
    expect(html).toContain('sha256:abababababab<')
    expect(html).not.toContain('acme.example')
    expect(html).not.toContain('aria-label="Publisher"')
  })

  it('offers Uninstall for built-ins and nothing for an unknown integration', async () => {
    installed.value = new Map()
    let html = await info()
    expect(html).not.toContain('info-card')
    expect(html).not.toContain('Uninstall')
    builtIn.value = new Set(['acme'])
    html = await info()
    expect(html).not.toContain('info-card')
    expect(html).toContain('Uninstall')
  })
})
