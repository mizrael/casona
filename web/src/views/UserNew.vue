<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import Seg from '../components/Seg.vue'
import { t } from '../i18n'

const router = useRouter()
const name = ref('')
const password = ref('')
const role = ref<'user' | 'admin'>('user')
const error = ref('')
const busy = ref(false)
const roles = computed(() => [
  { value: 'user' as const, label: t('users.user'), icon: 'house' as const },
  { value: 'admin' as const, label: t('users.admin'), icon: 'shield' as const },
])

async function create() {
  busy.value = true
  const { error: e, response } = await api.POST('/users', { body: { name: name.value, password: password.value, role: role.value } })
  busy.value = false
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  router.push({ name: 'users' })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'users' }" :aria-label="t('common.close')"><Icon name="x" /></RouterLink>
      <h1>{{ t('title.newUser') }}</h1>
    </header>
    <form @submit.prevent="create">
      <div class="field">
        <label for="n"><Icon name="user" />{{ t('common.name') }}</label>
        <input id="n" v-model="name" autocomplete="off" autocapitalize="none" required />
      </div>
      <div class="field">
        <label for="p"><Icon name="lock" />{{ t('common.password') }}</label>
        <input id="p" v-model="password" type="password" autocomplete="new-password" minlength="12" required />
      </div>
      <Seg v-model="role" :options="roles" :label="t('users.role')" />
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.create') }}</button></div>
    </form>
  </main>
</template>
