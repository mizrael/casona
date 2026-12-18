<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { api, errorText, type User } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { locale, t } from '../i18n'
import { me } from '../session'

const users = ref<User[]>([])
const error = ref('')
const lang = computed(() => me.value?.lang ?? locale.value)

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
      <template v-for="u in users" :key="u.id">
        <RouterLink v-if="u.id === me?.id" class="row" :to="{ name: 'profile' }" :aria-label="`${u.name}, ${t('users.yours', { lang: lang.toUpperCase() })}`">
          <span class="ico on"><Icon name="user" /></span>
          <span class="name">{{ u.name }}<small class="where"><Icon name="globe" />{{ lang.toUpperCase() }}</small></span>
          <span v-if="u.role === 'admin'" class="pill hot"><Icon name="shield" />{{ t('users.admin') }}</span>
          <span v-else class="pill">{{ t('users.user') }}</span>
          <span class="chev"><Icon name="next" /></span>
        </RouterLink>
        <div v-else class="row">
          <span class="ico"><Icon name="user" /></span>
          <span class="name">{{ u.name }}</span>
          <span v-if="u.role === 'admin'" class="pill hot"><Icon name="shield" />{{ t('users.admin') }}</span>
          <span v-else class="pill">{{ t('users.user') }}</span>
          <ConfirmButton :label="t('common.deleteName', { name: u.name })" :title="t('confirm.delete', { name: u.name })" :confirm="t('common.delete')" @confirm="remove(u.id)"><p>{{ t('confirm.user') }}</p></ConfirmButton>
        </div>
      </template>
    </section>
    <RouterLink class="btn fab" :to="{ name: 'user-new' }" :aria-label="t('title.newUser')"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
