<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { t } from '../i18n'
import { logout } from '../session'

const route = useRoute()
const router = useRouter()
const tabs = ref<HTMLElement>()

onMounted(() => tabs.value?.querySelector('[aria-current="page"]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' }))

async function signOut() {
  await logout()
  router.replace({ name: 'login' })
}
</script>

<template>
  <header class="top">
    <h1>{{ t('nav.settings') }}</h1>
    <button class="btn text" type="button" @click="signOut">{{ t('common.signOut') }}</button>
  </header>
  <nav ref="tabs" class="seg small settings-tabs" :aria-label="t('nav.settings')">
    <RouterLink :to="{ name: 'users' }" :aria-current="route.name === 'users' ? 'page' : undefined">{{ t('title.users') }}</RouterLink>
    <RouterLink :to="{ name: 'tokens' }" :aria-current="route.name === 'tokens' ? 'page' : undefined">{{ t('title.tokens') }}</RouterLink>
    <RouterLink :to="{ name: 'rooms' }" :aria-current="route.name === 'rooms' ? 'page' : undefined">{{ t('title.rooms') }}</RouterLink>
    <RouterLink :to="{ name: 'dashboards' }" :aria-current="route.name === 'dashboards' ? 'page' : undefined">{{ t('nav.dashboards') }}</RouterLink>
    <RouterLink :to="{ name: 'system' }" :aria-current="route.name === 'system' || route.name === 'logs' ? 'page' : undefined">{{ t('title.system') }}</RouterLink>
  </nav>
</template>
