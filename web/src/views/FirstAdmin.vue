<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'

const router = useRouter()
const code = ref('')
const name = ref('')
const password = ref('')
const busy = ref(false)
const error = ref('')
const badCode = ref(false)

async function create() {
  busy.value = true
  error.value = ''
  badCode.value = false
  const { error: e, response } = await api.POST('/first-run/admin', {
    params: { header: { 'x-casona-setup-code': code.value } },
    body: { name: name.value, password: password.value },
  })
  busy.value = false
  if (response.ok || response.status === 409) {
    router.replace({ name: 'login', query: { next: '/settings/address/setup' } })
    return
  }
  badCode.value = response.status === 403
  error.value = badCode.value ? 'Wrong setup code' : response.status === 429 ? 'Too many tries' : errorText(e)
}
</script>

<template>
  <main class="app narrow login">
    <div class="center brand-mark"><Icon name="house" size="xl" /></div>
    <form @submit.prevent="create">
      <div class="field">
        <label for="c"><Icon name="key" />Setup code</label>
        <input id="c" v-model="code" autocomplete="one-time-code" autocapitalize="characters" spellcheck="false" :aria-invalid="badCode ? 'true' : undefined" required />
      </div>
      <div class="field">
        <label for="u"><Icon name="user" />Name</label>
        <input id="u" v-model="name" autocomplete="username" autocapitalize="none" required />
      </div>
      <div class="field">
        <label for="p"><Icon name="lock" />Password</label>
        <input id="p" v-model="password" type="password" autocomplete="new-password" minlength="12" required />
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <RouterLink class="btn secondary" :to="{ name: 'first-run' }" aria-label="Back"><Icon name="back" /></RouterLink>
        <button class="btn block" :disabled="busy"><Icon name="check" />Create admin</button>
      </div>
    </form>
  </main>
</template>
