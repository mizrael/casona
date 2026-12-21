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
    { path: '/login', name: 'login', component: () => import('./views/Login.vue'), meta: { title: 'title.signIn', public: true } },
    { path: '/first-run', name: 'first-run', component: () => import('./views/FirstRun.vue'), meta: { title: 'title.welcome', public: true } },
    { path: '/first-run/admin', name: 'first-admin', component: () => import('./views/FirstAdmin.vue'), meta: { title: 'title.createAdmin', public: true } },
    { path: '/first-run/restore', name: 'first-restore', component: () => import('./views/Restore.vue'), meta: { title: 'title.restore', public: true } },
    { path: '/first-run/device', name: 'first-device', component: () => import('./views/FirstDevice.vue'), meta: { title: 'title.integrations', admin: true } },
    { path: '/', name: 'home', component: () => import('./views/Dashboard.vue'), meta: { title: 'title.home' } },
    { path: '/dashboards/new', name: 'dashboard-new', component: () => import('./views/DashboardNew.vue'), meta: { title: 'title.newDashboard', admin: true } },
    { path: '/dashboards/:id(\\d+)', name: 'dashboard', component: () => import('./views/Dashboard.vue'), meta: { title: 'title.dashboard' } },
    { path: '/dashboards/:id(\\d+)/add', name: 'widget-new', component: () => import('./views/WidgetWizard.vue'), meta: { title: 'title.addWidget', admin: true } },
    { path: '/room/:name?', redirect: '/' },
    { path: '/entity/:id', redirect: (to) => entityRedirect(String(to.params.id)) },
    { path: '/device/:id', name: 'device', component: () => import('./views/Device.vue'), meta: { title: 'title.device' } },
    { path: '/device/:id/edit', name: 'device-edit', component: () => import('./views/DeviceEdit.vue'), meta: { title: 'title.editDevice', admin: true } },
    { path: '/automations', name: 'automations', component: () => import('./views/Automations.vue'), meta: { title: 'title.automations', admin: true } },
    { path: '/automations/new', name: 'automation-new', component: () => import('./views/AutomationWizard.vue'), meta: { title: 'title.newAutomation', admin: true } },
    { path: '/automations/:id', name: 'automation', component: () => import('./views/AutomationWizard.vue'), meta: { title: 'title.automation', admin: true } },
    { path: '/devices', name: 'devices', component: () => import('./views/Devices.vue'), meta: { title: 'title.devices', admin: true } },
    { path: '/devices/:entry', name: 'device-group', component: () => import('./views/DeviceGroup.vue'), meta: { title: 'title.devices', admin: true } },
    { path: '/integrations', name: 'integrations', component: () => import('./views/Integrations.vue'), meta: { title: 'title.integrations', admin: true } },
    { path: '/integrations/add', name: 'integration-add', component: () => import('./views/IntegrationAdd.vue'), meta: { title: 'title.addIntegration', admin: true } },
    { path: '/integrations/install/:flow', name: 'integration-install', component: () => import('./views/IntegrationInstall.vue'), meta: { title: 'title.addIntegration', admin: true } },
    { path: '/integrations/:id/info', name: 'integration-info', component: () => import('./views/IntegrationInfo.vue'), meta: { title: 'title.integrationInfo', admin: true } },
    { path: '/integrations/:id/uninstall', name: 'integration-uninstall', component: () => import('./views/IntegrationUninstall.vue'), meta: { title: 'title.uninstall', admin: true } },
    { path: '/integrations/found', name: 'found', component: () => import('./views/Found.vue'), meta: { title: 'title.found', admin: true } },
    { path: '/integrations/:id', name: 'integration', component: () => import('./views/Integration.vue'), meta: { title: 'title.integration', admin: true } },
    { path: '/integrations/:id/setup', name: 'plugin-setup', component: () => import('./views/PluginSetup.vue'), meta: { title: 'title.setupIntegration', admin: true } },
    { path: '/settings', name: 'users', component: () => import('./views/Users.vue'), meta: { title: 'title.users', admin: true } },
    { path: '/settings/users/new', name: 'user-new', component: () => import('./views/UserNew.vue'), meta: { title: 'title.newUser', admin: true } },
    { path: '/settings/tokens', name: 'tokens', component: () => import('./views/Tokens.vue'), meta: { title: 'title.tokens', admin: true } },
    { path: '/settings/dashboards', name: 'dashboards', component: () => import('./views/Dashboards.vue'), meta: { title: 'nav.dashboards', admin: true } },
    { path: '/settings/dashboards/home', name: 'home-setting', component: () => import('./views/HomePicker.vue'), meta: { title: 'title.home', admin: true } },
    { path: '/settings/rooms', name: 'rooms', component: () => import('./views/Rooms.vue'), meta: { title: 'title.rooms', admin: true } },
    { path: '/settings/rooms/new', name: 'room-new', component: () => import('./views/RoomEdit.vue'), meta: { title: 'title.newRoom', admin: true } },
    { path: '/settings/rooms/:id(\\d+)', name: 'room-edit', component: () => import('./views/RoomEdit.vue'), meta: { title: 'title.room', admin: true } },
    { path: '/settings/logs', name: 'logs', component: () => import('./views/Logs.vue'), meta: { title: 'title.logs', admin: true } },
    { path: '/settings/system', name: 'system', component: () => import('./views/System.vue'), meta: { title: 'title.system', admin: true } },
    { path: '/settings/system/resources/:plugin?', name: 'resources', component: () => import('./views/Resources.vue'), meta: { title: 'title.resources', admin: true } },
    { path: '/settings/system/metrics/history', name: 'metric-history', component: () => import('./views/MetricHistory.vue'), meta: { title: 'title.metricHistory', admin: true } },
    { path: '/settings/system/recognition', name: 'recognition', component: () => import('./views/Recognition.vue'), meta: { title: 'title.recognition', admin: true } },
    { path: '/settings/system/update', name: 'update', component: () => import('./views/Update.vue'), meta: { title: 'title.update', admin: true } },
    { path: '/settings/system/backup', name: 'backup', component: () => import('./views/Backup.vue'), meta: { title: 'title.backup', admin: true } },
    { path: '/settings/system/backup/export', name: 'backup-export', component: () => import('./views/Export.vue'), meta: { title: 'title.export', admin: true } },
    { path: '/settings/system/backup/restore', name: 'backup-restore', component: () => import('./views/Restore.vue'), meta: { title: 'title.restore', admin: true } },
    { path: '/settings/logs/:id(\\d+)', name: 'log', component: () => import('./views/LogEntry.vue'), meta: { title: 'title.logEntry', admin: true } },
    { path: '/settings/address', name: 'address', component: () => import('./views/AddressStatus.vue'), meta: { title: 'title.address', admin: true } },
    { path: '/settings/address/setup', name: 'address-setup', component: () => import('./views/AddressWizard.vue'), meta: { title: 'title.address', admin: true } },
    { path: '/inbox', name: 'inbox', component: () => import('./views/Inbox.vue'), meta: { title: 'title.inbox' } },
    { path: '/profile', name: 'profile', component: () => import('./views/Profile.vue'), meta: { title: 'title.profile' } },
    { path: '/settings/tokens/new', name: 'token-new', component: () => import('./views/TokenNew.vue'), meta: { title: 'title.newToken', admin: true } },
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
  const current = router.currentRoute.value
  if (current.name !== 'login') router.replace({ name: 'login', query: current.fullPath === '/' ? {} : { next: current.fullPath } })
})
