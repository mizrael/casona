<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import Seg from '../components/Seg.vue'

const router = useRouter()
const name = ref('')
const password = ref('')
const role = ref<'user' | 'admin'>('user')
const error = ref('')
const busy = ref(false)
const roles = [
  { value: 'user' as const, label: 'User', icon: 'house' as const },
  { value: 'admin' as const, label: 'Admin', icon: 'shield' as const },
]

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
      <RouterLink class="icon-btn" :to="{ name: 'users' }" aria-label="Close"><Icon name="x" /></RouterLink>
      <h1>New user</h1>
    </header>
    <form @submit.prevent="create">
      <div class="field">
        <label for="n"><Icon name="user" />Name</label>
        <input id="n" v-model="name" autocomplete="off" autocapitalize="none" required />
      </div>
      <div class="field">
        <label for="p"><Icon name="lock" />Password</label>
        <input id="p" v-model="password" type="password" autocomplete="new-password" minlength="12" required />
      </div>
      <Seg v-model="role" :options="roles" label="Role" />
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />Create</button></div>
    </form>
  </main>
</template>
