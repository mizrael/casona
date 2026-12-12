import { createRouter, createWebHistory } from 'vue-router'
import { whenUnauthorized } from './api/client'
import { isAdmin, loadMe, setUser } from './session'

export function entityRedirect(id: string) {
  const dot = id.indexOf('.')
  return dot > 0 ? { path: `/device/${id.slice(0, dot)}`, query: { tile: id.slice(dot + 1) } } : '/'
}

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/login', name: 'login', component: () => import('./views/Login.vue'), meta: { title: 'Sign in', public: true } },
    { path: '/first-run', name: 'first-run', component: () => import('./views/FirstRun.vue'), meta: { title: 'Welcome', public: true } },
    { path: '/first-run/admin', name: 'first-admin', component: () => import('./views/FirstAdmin.vue'), meta: { title: 'Create admin', public: true } },
    { path: '/first-run/restore', name: 'first-restore', component: () => import('./views/Restore.vue'), meta: { title: 'Restore', public: true } },
    { path: '/', name: 'home', component: () => import('./views/Dashboard.vue'), meta: { title: 'Home' } },
    { path: '/dashboards/new', name: 'dashboard-new', component: () => import('./views/DashboardNew.vue'), meta: { title: 'New dashboard', admin: true } },
    { path: '/dashboards/:id(\\d+)', name: 'dashboard', component: () => import('./views/Dashboard.vue'), meta: { title: 'Dashboard' } },
    { path: '/dashboards/:id(\\d+)/add', name: 'widget-new', component: () => import('./views/WidgetWizard.vue'), meta: { title: 'Add widget', admin: true } },
    { path: '/room/:name?', redirect: '/' },
    { path: '/entity/:id', redirect: (to) => entityRedirect(String(to.params.id)) },
    { path: '/device/:id', name: 'device', component: () => import('./views/Device.vue'), meta: { title: 'Device' } },
    { path: '/device/:id/edit', name: 'device-edit', component: () => import('./views/DeviceEdit.vue'), meta: { title: 'Edit device', admin: true } },
    { path: '/automations', name: 'automations', component: () => import('./views/Automations.vue'), meta: { title: 'Automations', admin: true } },
    { path: '/automations/new', name: 'automation-new', component: () => import('./views/AutomationWizard.vue'), meta: { title: 'New automation', admin: true } },
    { path: '/automations/:id', name: 'automation', component: () => import('./views/AutomationWizard.vue'), meta: { title: 'Automation', admin: true } },
    { path: '/devices', name: 'devices', component: () => import('./views/Devices.vue'), meta: { title: 'Devices', admin: true } },
    { path: '/devices/:entry', name: 'device-group', component: () => import('./views/DeviceGroup.vue'), meta: { title: 'Devices', admin: true } },
    { path: '/integrations', name: 'integrations', component: () => import('./views/Integrations.vue'), meta: { title: 'Integrations', admin: true } },
    { path: '/integrations/found', name: 'found', component: () => import('./views/Found.vue'), meta: { title: 'Found', admin: true } },
    { path: '/integrations/:id', name: 'integration', component: () => import('./views/Integration.vue'), meta: { title: 'Integration', admin: true } },
    { path: '/integrations/:id/setup', name: 'plugin-setup', component: () => import('./views/PluginSetup.vue'), meta: { title: 'Set up integration', admin: true } },
    { path: '/settings', name: 'users', component: () => import('./views/Users.vue'), meta: { title: 'Users', admin: true } },
    { path: '/settings/users/new', name: 'user-new', component: () => import('./views/UserNew.vue'), meta: { title: 'New user', admin: true } },
    { path: '/settings/tokens', name: 'tokens', component: () => import('./views/Tokens.vue'), meta: { title: 'API tokens', admin: true } },
    { path: '/settings/rooms', name: 'rooms', component: () => import('./views/Rooms.vue'), meta: { title: 'Rooms', admin: true } },
    { path: '/settings/rooms/new', name: 'room-new', component: () => import('./views/RoomEdit.vue'), meta: { title: 'New room', admin: true } },
    { path: '/settings/rooms/:id(\\d+)', name: 'room-edit', component: () => import('./views/RoomEdit.vue'), meta: { title: 'Room', admin: true } },
    { path: '/settings/logs', name: 'logs', component: () => import('./views/Logs.vue'), meta: { title: 'Logs', admin: true } },
    { path: '/settings/system', name: 'system', component: () => import('./views/System.vue'), meta: { title: 'System', admin: true } },
    { path: '/settings/system/backup', name: 'backup', component: () => import('./views/Backup.vue'), meta: { title: 'Backup', admin: true } },
    { path: '/settings/system/backup/export', name: 'backup-export', component: () => import('./views/Export.vue'), meta: { title: 'Export', admin: true } },
    { path: '/settings/system/backup/restore', name: 'backup-restore', component: () => import('./views/Restore.vue'), meta: { title: 'Restore', admin: true } },
    { path: '/settings/logs/:id(\\d+)', name: 'log', component: () => import('./views/LogEntry.vue'), meta: { title: 'Log entry', admin: true } },
    { path: '/settings/address', name: 'address', component: () => import('./views/AddressStatus.vue'), meta: { title: 'Secure address', admin: true } },
    { path: '/settings/address/setup', name: 'address-setup', component: () => import('./views/AddressWizard.vue'), meta: { title: 'Secure address', admin: true } },
    { path: '/settings/tokens/new', name: 'token-new', component: () => import('./views/TokenNew.vue'), meta: { title: 'New API token', admin: true } },
    { path: '/:rest(.*)*', redirect: '/' },
  ],
})

router.beforeEach(async (to) => {
  if (to.meta.public) return true
  const user = await loadMe()
  if (!user) return { name: 'login', query: to.fullPath === '/' ? {} : { next: to.fullPath } }
  if (to.meta.admin && !isAdmin()) return { name: 'home' }
  return true
})

whenUnauthorized(() => {
  setUser(null)
  if (router.currentRoute.value.name !== 'login') router.replace({ name: 'login' })
})
