<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { api, errorText, type StoredAutomation } from '../api/client'
import { fromBody, nameFromId, type Draft } from '../automation'
import ConfirmButton from '../components/ConfirmButton.vue'
import Icon from '../components/Icon.vue'
import Toggle from '../components/Toggle.vue'
import { t } from '../i18n'
import type { IconName } from '../icons'

const list = ref<StoredAutomation[]>([])
const loaded = ref(false)
const error = ref('')

async function load() {
  const { data } = await api.GET('/automations')
  list.value = data ?? []
  loaded.value = true
}

onMounted(load)

function flow(draft: Draft | null): IconName[] {
  if (!draft) return []
  const when: Record<Draft['when']['kind'], IconName> = { threshold: 'thermo', onoff: 'power', event: 'bell', time: 'clock' }
  const onlyIf: Record<Draft['onlyIf']['kind'], IconName | null> = { always: null, between: 'moon', onoff: 'power' }
  const act: Record<Draft['act']['kind'], IconName> = { switch: 'bulb', mode: 'flame', press: 'hand' }
  return [when[draft.when.kind], onlyIf[draft.onlyIf.kind], act[draft.act.kind]].filter((i): i is IconName => i !== null)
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
    <header class="top"><h1>{{ t('nav.automations') }}</h1></header>
    <p class="error" role="alert">{{ error }}</p>
    <div v-if="loaded && list.length === 0" class="empty" role="img" :aria-label="t('automation.empty')"><Icon name="zap" /></div>
    <div class="grid">
      <div v-for="a in list" :key="a.id" class="card row">
        <component :is="fromBody(a.id, a) ? RouterLink : 'span'" :to="{ name: 'automation', params: { id: a.id } }" class="link">
          <span class="name">
            {{ nameFromId(a.id) }}
            <span class="flow" aria-hidden="true">
              <template v-for="(i, n) in flow(fromBody(a.id, a))" :key="n">
                <Icon v-if="n > 0" name="arrow" />
                <span class="ico"><Icon :name="i" /></span>
              </template>
            </span>
          </span>
        </component>
        <ConfirmButton v-if="!fromBody(a.id, a)" :label="t('common.deleteName', { name: nameFromId(a.id) })" :title="t('confirm.delete', { name: nameFromId(a.id) })" :confirm="t('common.delete')" @confirm="remove(a.id)"><p>{{ t('confirm.automation') }}</p></ConfirmButton>
        <Toggle :on="a.enabled ?? true" :label="nameFromId(a.id)" @toggle="toggle(a)" />
      </div>
    </div>
    <RouterLink class="btn fab" :to="{ name: 'automation-new' }" :aria-label="t('title.newAutomation')"><Icon name="plus" size="lg" /></RouterLink>
  </main>
</template>
