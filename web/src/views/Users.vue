<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { api, errorText, type User } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { me } from '../session'

const users = ref<User[]>([])
const error = ref('')

async function load() {
  const { data } = await api.GET('/users')
  users.value = data ?? []
}

onMounted(load)

async function remove(id: number) {
  const { error: e, response } = await api.DELETE('/users/{id}', { params: { path: { id } } })
  if (!response.ok) error.value = errorText(e)
  await load()
}
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <p class="error" role="alert">{{ error }}</p>
    <section class="card">
      <div v-for="u in users" :key="u.id" class="row">
        <span :class="['ico', { on: u.id === me?.id }]"><Icon name="user" /></span>
        <span class="name">{{ u.name }}</span>
        <span v-if="u.role === 'admin'" class="pill hot"><Icon name="shield" />Admin</span>
        <span v-else class="pill">User</span>
        <ConfirmButton v-if="u.id !== me?.id" :label="`Delete ${u.name}`" :confirm="`Delete ${u.name}`" @confirm="remove(u.id)" />
      </div>
    </section>
    <RouterLink class="btn fab" :to="{ name: 'user-new' }" aria-label="New user"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
