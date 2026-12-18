<script setup lang="ts">
import { computed, ref } from 'vue'
import { api, errorText } from '../api/client'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import SettingsHeader from '../components/SettingsHeader.vue'
import { t } from '../i18n'
import { MAX_DASHBOARDS, layout, loadLayout } from '../layout'

const error = ref('')
const home = computed(() => layout.dashboards.find((d) => d.home))

async function remove(id: number) {
  const { response, error: e } = await api.DELETE('/dashboards/{id}', { params: { path: { id } } })
  error.value = response.ok ? '' : errorText(e)
  if (response.ok) layout.dashboards = layout.dashboards.filter((d) => d.id !== id)
  void loadLayout()
}
</script>

<template>
  <main class="app narrow">
    <SettingsHeader />
    <p class="error" role="alert">{{ error }}</p>
    <RouterLink class="card row" :to="{ name: 'home-setting' }">
      <span class="ico on"><Icon name="house" /></span>
      <span class="name">{{ t('title.home') }}<small>{{ home?.name ?? t('dashboard.auto') }}</small></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
    <section v-if="layout.dashboards.length" class="card">
      <div v-for="d in layout.dashboards" :key="d.id" class="row roomrow">
        <RouterLink :to="d.home ? { name: 'home' } : { name: 'dashboard', params: { id: d.id } }">
          <span class="ico"><Icon name="layout" /></span>
          <span class="name">{{ d.name }}</span>
          <span class="pill" :aria-label="t(d.widgets.length === 1 ? 'dashboard.widgets.one' : 'dashboard.widgets.other', { n: d.widgets.length })"><Icon name="layout" />{{ d.widgets.length }}</span>
        </RouterLink>
        <ConfirmButton :label="t('common.deleteName', { name: d.name })" :title="t('confirm.delete', { name: d.name })" :confirm="t('common.delete')" @confirm="remove(d.id)">
          <p v-if="d.widgets.length">{{ t(d.widgets.length === 1 ? 'confirm.dashboard.one' : 'confirm.dashboard.other', { n: d.widgets.length }) }}</p>
        </ConfirmButton>
      </div>
    </section>
    <RouterLink v-if="layout.dashboards.length < MAX_DASHBOARDS" class="btn fab" :to="{ name: 'dashboard-new' }" :aria-label="t('title.newDashboard')"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
