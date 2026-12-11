import { createRouter, createWebHistory } from 'vue-router'
import { whenUnauthorized } from './api/client'
import { isAdmin, loadMe, setUser } from './session'

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/login', name: 'login', component: () => import('./views/Login.vue'), meta: { public: true } },
    { path: '/', name: 'home', component: () => import('./views/Home.vue') },
    { path: '/room/:name?', name: 'room', component: () => import('./views/Room.vue') },
    { path: '/entity/:id', name: 'entity', component: () => import('./views/Entity.vue') },
    { path: '/device/:id/edit', name: 'device-edit', component: () => import('./views/DeviceEdit.vue'), meta: { admin: true } },
    { path: '/automations', name: 'automations', component: () => import('./views/Automations.vue'), meta: { admin: true } },
    { path: '/automations/new', name: 'automation-new', component: () => import('./views/AutomationWizard.vue'), meta: { admin: true } },
    { path: '/automations/:id', name: 'automation', component: () => import('./views/AutomationWizard.vue'), meta: { admin: true } },
    { path: '/devices', name: 'devices', component: () => import('./views/Devices.vue'), meta: { admin: true } },
    { path: '/devices/:entry', name: 'device-group', component: () => import('./views/DeviceGroup.vue'), meta: { admin: true } },
    { path: '/integrations', name: 'integrations', component: () => import('./views/Integrations.vue'), meta: { admin: true } },
    { path: '/integrations/found', name: 'found', component: () => import('./views/Found.vue'), meta: { admin: true } },
    { path: '/integrations/:id', name: 'integration', component: () => import('./views/Integration.vue'), meta: { admin: true } },
    { path: '/integrations/:id/setup', name: 'plugin-setup', component: () => import('./views/PluginSetup.vue'), meta: { admin: true } },
    { path: '/settings', name: 'users', component: () => import('./views/Users.vue'), meta: { admin: true } },
    { path: '/settings/users/new', name: 'user-new', component: () => import('./views/UserNew.vue'), meta: { admin: true } },
    { path: '/settings/tokens', name: 'tokens', component: () => import('./views/Tokens.vue'), meta: { admin: true } },
    { path: '/settings/logs', name: 'logs', component: () => import('./views/Logs.vue'), meta: { admin: true } },
    { path: '/settings/tokens/new', name: 'token-new', component: () => import('./views/TokenNew.vue'), meta: { admin: true } },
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
