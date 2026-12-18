<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type Schemas } from '../api/client'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { installError, loadInstaller, pollFlow } from '../installer'
import { pluginTitle } from '../integrations'
import { useInventory } from '../inventory'
import { usePageTitle } from '../title'

const MAX_ROWS = 4
const route = useRoute()
const router = useRouter()
const id = computed(() => String(route.params.id))
usePageTitle(() => pluginTitle(id.value))
const usage = ref<Schemas['Usage'] | null>(null)
const busy = ref(false)
const error = ref('')
let gone = false
const { load } = useInventory()

const rows = computed(() => [
  ...(usage.value?.dashboards ?? []).map((d) => ({ key: `d${d.id}`, icon: 'layout' as const, name: d.name })),
  ...(usage.value?.automations ?? []).map((a) => ({ key: `a${a.id}`, icon: 'zap' as const, name: a.name })),
])
const shown = computed(() => rows.value.slice(0, MAX_ROWS))
const more = computed(() => rows.value.length - shown.value.length)

onMounted(async () => {
  const { data } = await api.GET('/plugins/{id}/usage', { params: { path: { id: id.value } } })
  if (!gone) usage.value = data ?? null
})
onBeforeUnmount(() => {
  gone = true
})

async function uninstall() {
  busy.value = true
  error.value = ''
  const { data, error: failed } = await api.DELETE('/plugins/{id}', { params: { path: { id: id.value } } })
  const result = data ? await pollFlow(data.flow, () => gone) : null
  if (gone) return
  busy.value = false
  if (result?.status === 'done') {
    await Promise.all([load(), loadInstaller()])
    await router.replace({ name: 'integrations' })
  } else {
    error.value = installError(result?.status === 'failed' ? result.code : failed)
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'integration', params: { id } }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1>{{ t('install.uninstallQ', { name: pluginTitle(id) }) }}</h1>
    </header>
    <section class="card">
      <div class="stats">
        <div class="stat"><Icon name="users" size="lg" /><b>{{ usage?.entries ?? '–' }}</b><span>{{ t('integrations.connections') }}</span></div>
        <div class="stat"><Icon name="cpu" size="lg" /><b>{{ usage?.devices ?? '–' }}</b><span>{{ t('nav.devices') }}</span></div>
      </div>
      <div v-if="shown.length" class="used">
        <div v-for="(r, i) in shown" :key="r.key" class="row">
          <span class="ico"><Icon :name="r.icon" /></span><span class="name">{{ r.name }}</span>
          <span v-if="more && i === shown.length - 1" class="pill">+{{ more }}</span>
        </div>
      </div>
    </section>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <div class="actions">
      <button class="btn danger fill block" type="button" :disabled="busy || !usage" @click="uninstall">
        <template v-if="busy"><Icon name="auto" class="spin" />{{ t('common.working') }}</template>
        <template v-else><Icon name="trash" />{{ t('install.uninstall') }}</template>
      </button>
    </div>
  </main>
</template>
