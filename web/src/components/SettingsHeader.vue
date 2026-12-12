<script setup lang="ts">
import { useRoute, useRouter } from 'vue-router'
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
    <h1>Settings</h1>
    <button class="icon-btn" type="button" aria-label="Sign out" @click="signOut"><Icon name="logout" /></button>
  </header>
  <nav class="seg small four five settings-tabs" aria-label="Settings">
    <RouterLink :to="{ name: 'users' }" :aria-current="route.name === 'users' ? 'page' : undefined"><Icon name="users" />Users</RouterLink>
    <RouterLink :to="{ name: 'tokens' }" :aria-current="route.name === 'tokens' ? 'page' : undefined"><Icon name="key" />API tokens</RouterLink>
    <RouterLink :to="{ name: 'rooms' }" :aria-current="route.name === 'rooms' ? 'page' : undefined"><Icon name="house" />Rooms</RouterLink>
    <RouterLink :to="{ name: 'logs' }" :aria-current="route.name === 'logs' ? 'page' : undefined"><Icon name="log" />Logs</RouterLink>
    <RouterLink :to="{ name: 'system' }" :aria-current="route.name === 'system' ? 'page' : undefined"><Icon name="shield" />System</RouterLink>
  </nav>
</template>
