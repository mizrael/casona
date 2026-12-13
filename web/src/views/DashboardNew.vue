<script setup lang="ts">
import { ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { layout, loadLayout } from '../layout'

const router = useRouter()
const name = ref('')
const error = ref('')
const busy = ref(false)

async function create() {
  busy.value = true
  const { data, error: e } = await api.POST('/dashboards', { body: { name: name.value } })
  busy.value = false
  if (!data) {
    error.value = errorText(e)
    return
  }
  layout.dashboards.push(data)
  void loadLayout()
  router.replace({ name: 'dashboard', params: { id: data.id }, query: { edit: '1' } })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button class="icon-btn" type="button" :aria-label="t('common.close')" @click="router.back()"><Icon name="x" /></button>
      <h1><Icon name="layout" /><span class="sr">{{ t('title.newDashboard') }}</span></h1>
    </header>
    <form @submit.prevent="create">
      <div class="field">
        <label for="name"><Icon name="edit" />{{ t('common.name') }}</label>
        <input id="name" v-model="name" maxlength="40" required autocomplete="off" />
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions"><button class="btn block" :disabled="busy"><Icon name="check" />{{ t('common.create') }}</button></div>
    </form>
  </main>
</template>
