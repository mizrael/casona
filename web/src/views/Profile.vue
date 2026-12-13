<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import { locale, t, type Lang } from '../i18n'
import { isAdmin, me, setUser } from '../session'

const router = useRouter()
const back = computed(() => ({ name: isAdmin() ? 'users' : 'home' }))
const lang = ref<Lang>(me.value?.lang ?? locale.value)
const password = ref('')
const current = ref('')
const error = ref('')
const busy = ref(false)
const langs: { value: Lang; code: string; label: string }[] = [
  { value: 'en', code: 'EN', label: 'English' },
  { value: 'it', code: 'IT', label: 'Italiano' },
]

async function save() {
  if (password.value && [...password.value].length < 12) {
    error.value = t('profile.tooShort')
    return
  }
  busy.value = true
  const body = password.value ? { lang: lang.value, password: password.value, current_password: current.value } : { lang: lang.value }
  try {
    const { data, error: e, response } = await api.PATCH('/auth/me', { body })
    if (!data) {
      error.value = response.status === 403 ? t('profile.wrongPassword') : errorText(e)
      return
    }
    setUser(data)
    router.push(back.value)
  } catch {
    error.value = t('common.error')
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="back" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1><span class="ico on"><Icon name="user" /></span>{{ me?.name }}</h1>
    </header>
    <form @submit.prevent="save">
      <div class="pick" role="group" :aria-label="t('profile.language')">
        <h3><Icon name="globe" />{{ t('profile.language') }}</h3>
        <button v-for="l in langs" :key="l.value" class="choice" type="button" :lang="l.value" :aria-pressed="lang === l.value" @click="lang = l.value">
          <span :class="['ico', 'code', { on: lang === l.value }]">{{ l.code }}</span><span>{{ l.label }}</span>
        </button>
      </div>
      <div class="field">
        <label for="pw"><Icon name="lock" />{{ t('profile.password') }}</label>
        <input id="pw" v-model="password" type="password" autocomplete="new-password" minlength="12" />
      </div>
      <div v-if="password" class="field">
        <label for="cur"><Icon name="lock" />{{ t('profile.current') }}</label>
        <input id="cur" v-model="current" type="password" autocomplete="current-password" required />
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.save') }}</button></div>
    </form>
  </main>
</template>
