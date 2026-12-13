<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { setUser } from '../session'

const route = useRoute()
const router = useRouter()
const name = ref('')
const password = ref('')
const busy = ref(false)
const error = ref('')

onMounted(async () => {
  const { data } = await api.GET('/first-run')
  if (data?.fresh) router.replace({ name: 'first-run' })
})

async function submit() {
  busy.value = true
  error.value = ''
  const { data, response } = await api.POST('/auth/login', { body: { name: name.value, password: password.value } })
  busy.value = false
  if (!data) {
    error.value = response.status === 429 ? t('common.tooManyTries') : t('login.wrong')
    password.value = ''
    return
  }
  setUser(data)
  const next = typeof route.query.next === 'string' && route.query.next.startsWith('/') && !route.query.next.startsWith('//') ? route.query.next : '/'
  router.replace(next)
}
</script>

<template>
  <main class="app narrow login">
    <div class="center brand-mark"><Icon name="house" size="xl" /></div>
    <h1 class="center">Casona</h1>
    <form @submit.prevent="submit">
      <div class="field">
        <label for="u"><Icon name="user" />{{ t('common.name') }}</label>
        <input id="u" v-model="name" autocomplete="username" autocapitalize="none" required />
      </div>
      <div class="field">
        <label for="p"><Icon name="lock" />{{ t('common.password') }}</label>
        <input id="p" v-model="password" type="password" autocomplete="current-password" required />
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy">{{ t('title.signIn') }}</button></div>
    </form>
  </main>
</template>
