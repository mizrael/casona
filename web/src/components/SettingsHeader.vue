<script setup lang="ts">
import { useRoute, useRouter } from 'vue-router'
import { t } from '../i18n'
import { logout } from '../session'
import Icon from './Icon.vue'

const route = useRoute()
const router = useRouter()

async function signOut() {
  await logout()
  router.replace({ name: 'login' })
}
</script>

<template>
  <header class="top">
    <h1>{{ t('nav.settings') }}</h1>
    <button class="icon-btn" type="button" :aria-label="t('common.signOut')" @click="signOut"><Icon name="logout" /></button>
  </header>
  <nav class="seg small four five settings-tabs" :aria-label="t('nav.settings')">
    <RouterLink :to="{ name: 'users' }" :aria-current="route.name === 'users' ? 'page' : undefined"><Icon name="users" />{{ t('title.users') }}</RouterLink>
    <RouterLink :to="{ name: 'tokens' }" :aria-current="route.name === 'tokens' ? 'page' : undefined"><Icon name="key" />{{ t('title.tokens') }}</RouterLink>
    <RouterLink :to="{ name: 'rooms' }" :aria-current="route.name === 'rooms' ? 'page' : undefined"><Icon name="house" />{{ t('title.rooms') }}</RouterLink>
    <RouterLink :to="{ name: 'dashboards' }" :aria-current="route.name === 'dashboards' ? 'page' : undefined"><Icon name="layout" />{{ t('nav.dashboards') }}</RouterLink>
    <RouterLink :to="{ name: 'system' }" :aria-current="route.name === 'system' || route.name === 'logs' ? 'page' : undefined"><Icon name="shield" />{{ t('title.system') }}</RouterLink>
  </nav>
</template>
