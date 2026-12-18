import { createSSRApp, ref } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { afterEach, expect, it, vi } from 'vitest'
import { setLang } from './i18n'
import { emptyState, live } from './live'
import CameraView from './components/CameraView.vue'

vi.mock('./logs', async (actual) => ({ ...(await actual<typeof import('./logs')>()), useLogs: () => ({ logs: ref([]) }) }))
import DeviceEdit from './views/DeviceEdit.vue'
import DeviceGroup from './views/DeviceGroup.vue'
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
  live.devices.set('d', { id: 'd', plugin: 'p', entry: 'e', key: 'k', name: 'Node', room: null, available: true, enabled: true, always_on: false })
  setLang('en')
  expect(await screen()).toMatch(/Not connected[\s\S]*Node/)
})

async function edit(id: string) {
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/devices/:id/edit', name: 'device-edit', component: DeviceEdit }, { path: '/devices/:id', name: 'device', component: DeviceEdit }, { path: '/group/:entry', name: 'device-group', component: DeviceEdit }] })
  await router.push(`/devices/${id}/edit`)
  return renderToString(createSSRApp(DeviceEdit).use(router))
}

it('offers live view modes on cameras and warns only for battery cameras kept always on', async () => {
  const base = { plugin: 'tapo', entry: 'e', room: null, available: true, enabled: true }
  const camera = (device: string) => ({ id: `${device}.camera`, device, key: 'camera', kind: 'camera' as const, name: 'Camera', state: null, unit: null, available: true })
  live.devices.set('bell', { ...base, id: 'bell', key: 'bell', name: 'Door', model: 'D230', always_on: true })
  live.devices.set('hall', { ...base, id: 'hall', key: 'hall', name: 'Hall', model: 'C100', always_on: true })
  live.devices.set('plug', { ...base, id: 'plug', key: 'plug', name: 'Plug', always_on: false })
  live.entities.set('bell.camera', camera('bell'))
  live.entities.set('hall.camera', camera('hall'))
  const bell = await edit('bell')
  expect(bell).toContain('Always on')
  expect(bell).toContain('Always on drains the battery')
  const hall = await edit('hall')
  expect(hall).toContain('Always on')
  expect(hall).not.toContain('drains the battery')
  expect(bell).not.toContain('Preview')
  live.devices.set('bell', { ...base, id: 'bell', key: 'bell', name: 'Door', model: 'D230', always_on: false, snapshot_minutes: 60 })
  const preview = await edit('bell')
  expect(preview).toContain('Preview')
  expect(preview).toContain('Each preview wakes the camera')
  expect(hall).not.toContain('Preview')
  expect(await edit('plug')).not.toContain('Always on')
  setLang('it')
  expect(await edit('bell')).toContain('Ogni anteprima sveglia la telecamera')
})

it('removes a device through its connection page', async () => {
  live.devices.set('plug', { plugin: 'tapo', entry: 'e1', room: null, available: true, enabled: true, id: 'plug', key: 'plug', name: 'Plug', always_on: false })
  expect(await edit('plug')).toMatch(/href="\/group\/e1"[^>]*>[\s\S]*Remove/)
})

it('waits for a tap before streaming a manual camera', async () => {
  const manual = await renderToString(createSSRApp(CameraView, { entity: 'c.camera', manual: true }))
  expect(manual).toContain('aria-label="Play"')
  expect(manual).not.toContain('aria-label="Pause"')
  expect(await renderToString(createSSRApp(CameraView, { entity: 'c.camera' }))).not.toContain('aria-label="Play"')
})

it('asks before removing a connection, naming every device that goes', async () => {
  const base = { plugin: 'tapo', entry: 'e1', room: null, available: true, enabled: true, always_on: false }
  live.devices.set('hub', { ...base, id: 'hub', key: 'hub', name: 'Hub' })
  live.devices.set('door', { ...base, id: 'door', key: 'door', name: 'Door', parent: 'hub' })
  const group = async () => {
    const names = ['integrations', 'integration', 'device', 'device-edit', 'logs', 'plugin-setup']
    const routes = [{ path: '/group/:entry', name: 'device-group', component: DeviceGroup }, ...names.map((name) => ({ path: `/${name}/:id?`, name, component: DeviceGroup }))]
    const router = createRouter({ history: createMemoryHistory(), routes })
    await router.push('/group/e1')
    return renderToString(createSSRApp(DeviceGroup).use(router))
  }
  const html = await group()
  expect(html).toMatch(/<dialog[^>]*class="confirm"[\s\S]*Remove 2 devices\?[\s\S]*<li>[\s\S]*Door[\s\S]*autofocus[^>]*>Cancel[\s\S]*>Remove<\/button>/)
  live.devices.delete('door')
  const single = await group()
  expect(single).toContain('Remove Hub?')
  expect(single).not.toContain('<li>')
  setLang('it')
  expect(await group()).toContain('Rimuovere Hub?')
})
