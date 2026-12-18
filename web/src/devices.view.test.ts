import { createSSRApp, h } from 'vue'
import { renderToString } from 'vue/server-renderer'
import { createMemoryHistory, createRouter } from 'vue-router'
import { afterEach, expect, it } from 'vitest'
import { setLang, t } from './i18n'
import { emptyState, live } from './live'
import CameraView from './components/CameraView.vue'

import DeviceEdit from './views/DeviceEdit.vue'
import ConfirmButton from './components/ConfirmButton.vue'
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

it('removes a device from its edit page, naming the connection and every device that goes', async () => {
  const base = { plugin: 'tapo', entry: 'e1', room: null, available: true, enabled: true, always_on: false }
  live.devices.set('plug', { ...base, id: 'plug', key: 'plug', name: 'Plug' })
  live.devices.set('outlet', { ...base, id: 'outlet', key: 'outlet', name: 'Outlet', parent: 'plug' })
  const html = await edit('plug')
  expect(html).not.toContain('href="/group/e1"')
  expect(html).toMatch(/aria-haspopup="dialog"[^>]*>[\s\S]*Remove[\s\S]*?<\/button><dialog[^>]*class="confirm"[\s\S]*Remove Plug and its 2 devices\?[\s\S]*Outlet[\s\S]*>Cancel/)
})

it('waits for a tap before streaming a manual camera', async () => {
  const manual = await renderToString(createSSRApp(CameraView, { entity: 'c.camera', manual: true }))
  expect(manual).toContain('aria-label="Play"')
  expect(manual).not.toContain('aria-label="Pause"')
  expect(await renderToString(createSSRApp(CameraView, { entity: 'c.camera' }))).not.toContain('aria-label="Play"')
})

it('confirms in a dialog that names what goes, with focus on Cancel', async () => {
  const render = () => renderToString(createSSRApp({
    render: () => h(ConfirmButton, { label: 'Remove', title: t('devices.removeCount', { name: 'Hub', n: 2 }), confirm: t('common.remove') }, () => h('p', t('confirm.connection'))),
  }))
  const html = await render()
  expect(html).toMatch(/aria-haspopup="dialog"[\s\S]*<dialog[^>]*class="confirm"[\s\S]*Remove Hub and its 2 devices\?[\s\S]*stop working[\s\S]*autofocus[^>]*>Cancel[\s\S]*>Remove<\/button>/)
  setLang('it')
  expect(await render()).toMatch(/Rimuovere Hub e i suoi 2 dispositivi\?[\s\S]*>Annulla/)
})
