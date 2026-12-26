<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { api, errorText, type StoredAutomation } from '../api/client'
import { fromBody, nameFromId, sentence } from '../automation'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import Toggle from '../components/Toggle.vue'
import { t } from '../i18n'
import { live } from '../live'

const list = ref<StoredAutomation[]>([])
const loaded = ref(false)
const error = ref('')

async function load() {
  const { data } = await api.GET('/automations')
  list.value = data ?? []
  loaded.value = true
}

onMounted(load)

function entityName(id: string): string {
  const entity = live.entities.get(id)
  const device = entity && live.devices.get(entity.device)
  if (!entity) return id
  if (!device || device.name === entity.name) return entity.name
  const siblings = [...live.entities.values()].filter((e) => e.device === device.id).length
  return siblings > 1 ? `${device.name} ${entity.name.toLowerCase()}` : device.name
}

async function toggle(a: StoredAutomation) {
  const fresh = await api.GET('/automations/{id}', { params: { path: { id: a.id } } })
  if (!fresh.data) {
    await load()
    return
  }
  const { id, ...body } = fresh.data
  const next = { ...body, enabled: !(body.enabled ?? true) }
  const { error: e, response } = await api.PUT('/automations/{id}', { params: { path: { id } }, body: next })
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  Object.assign(a, next)
}

async function remove(id: string) {
  await api.DELETE('/automations/{id}', { params: { path: { id } } })
  await load()
}
</script>

<template>
  <main class="app">
    <header class="top">
      <h1>{{ t('nav.automations') }}</h1>
      <RouterLink class="btn" :to="{ name: 'automation-new' }"><Icon name="plus" />{{ t('title.newAutomation') }}</RouterLink>
    </header>
    <p class="error" role="alert">{{ error }}</p>
    <div v-if="loaded && list.length === 0" class="empty state">
      <strong>{{ t('automation.empty') }}</strong>
    </div>
    <section v-else-if="list.length" class="card list">
      <div v-for="a in list" :key="a.id" :class="['row', { off: a.enabled === false }]">
        <component :is="fromBody(a.id, a) ? RouterLink : 'span'" :to="{ name: 'automation', params: { id: a.id } }" class="link">
          <span class="name">{{ nameFromId(a.id) }}<small>{{ sentence(a, entityName) }}</small></span>
        </component>
        <ConfirmButton v-if="!fromBody(a.id, a)" :label="t('common.deleteName', { name: nameFromId(a.id) })" :title="t('confirm.delete', { name: nameFromId(a.id) })" :confirm="t('common.delete')" @confirm="remove(a.id)"><p>{{ t('confirm.automation') }}</p></ConfirmButton>
        <Toggle :on="a.enabled ?? true" :label="nameFromId(a.id)" @toggle="toggle(a)" />
      </div>
    </section>
  </main>
</template>
