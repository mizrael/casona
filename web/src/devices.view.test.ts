import { createSSRApp } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { afterEach, expect, it } from 'vitest'
import { setLang } from './i18n'
import { emptyState, live } from './live'
import Devices from './views/Devices.vue'

async function screen() {
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/devices', name: 'devices', component: Devices }, { path: '/devices/:id', name: 'device', component: Devices }] })
  await router.push('/devices')
  return renderToString(createSSRApp(Devices).use(router))
}

afterEach(() => {
  Object.assign(live, emptyState())
  setLang('en')
})

it('shows connecting, then not connected once the live socket drops', async () => {
  expect(await screen()).toContain('Connecting…')
  live.lost = true
  const html = await screen()
  expect(html).toContain('Not connected')
  expect(html).not.toContain('Connecting…')
  setLang('it')
  expect(await screen()).toContain('Non connesso')
  live.devices.set('d', { id: 'd', plugin: 'p', entry: 'e', key: 'k', name: 'Node', room: null, available: true, enabled: true })
  setLang('en')
  expect(await screen()).toMatch(/Not connected[\s\S]*Node/)
})
