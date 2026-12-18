<script setup lang="ts">
import { computed, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, errorText } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { homeId, layout, loadLayout } from '../layout'
import type { IconName } from '../icons'

const router = useRouter()
const error = ref('')
const busy = ref(false)
const options = computed<{ id: number | null; icon: IconName; name: string }[]>(() => [
  { id: null, icon: 'auto', name: t('dashboard.auto') },
  ...layout.dashboards.map((d) => ({ id: d.id, icon: 'layout' as IconName, name: d.name })),
])

async function pick(id: number | null) {
  busy.value = true
  try {
    const { response, error: e } = await api.PUT('/home', { body: { dashboard: id } })
    if (!response.ok) {
      error.value = errorText(e)
      return
    }
  } catch {
    error.value = t('common.offline')
    return
  } finally {
    busy.value = false
  }
  layout.dashboards = layout.dashboards.map((d) => ({ ...d, home: d.id === id }))
  void loadLayout()
  router.replace({ name: 'dashboards' })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'dashboards' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1><Icon name="house" />{{ t('title.home') }}</h1>
    </header>
    <p class="error" role="alert">{{ error }}</p>
    <section class="card" role="radiogroup" :aria-label="t('title.home')">
      <button
        v-for="o in options"
        :key="o.id ?? 'auto'"
        class="row pick"
        type="button"
        role="radio"
        :aria-checked="o.id === homeId()"
        :disabled="busy"
        @click="pick(o.id)"
      >
        <span :class="['ico', { on: o.id === homeId() }]"><Icon :name="o.icon" /></span>
        <span class="name">{{ o.name }}</span>
        <span v-if="o.id === homeId()" class="picked"><Icon name="check" /></span>
      </button>
    </section>
  </main>
</template>
