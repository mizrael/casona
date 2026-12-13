<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, type LogDetail } from '../api/client'
import Icon from '../components/Icon.vue'
import LogList from '../components/LogList.vue'
import { t } from '../i18n'
import { LEVEL_ICON, pluginTitle } from '../integrations'
import { bytes, detailTime, fields, raw } from '../logs'
import { latest } from '../throttle'

const LEVEL_LABEL = { info: 'logs.info', warning: 'logs.warning', error: 'common.error' } as const

const route = useRoute()
const router = useRouter()
const id = computed(() => Number(route.params.id))
const log = ref<LogDetail>()
const missing = ref(false)
const copied = ref(false)

const load = latest(
  async () => {
    const { data } = await api.GET('/logs/{id}', { params: { path: { id: id.value } } })
    return data
  },
  (data) => {
    log.value = data
    missing.value = data === undefined
    copied.value = false
  },
)
watch(id, load, { immediate: true })

const rows = computed(() => (log.value ? fields(log.value) : []))
const text = computed(() => (log.value ? raw(log.value) : ''))

async function copy() {
  try {
    await navigator.clipboard.writeText(text.value)
    copied.value = true
  } catch {
    copied.value = false
  }
}

function back() {
  if (window.history.state?.back) router.back()
  else router.push({ name: 'logs' })
}
</script>

<template>
  <main class="app log-detail">
    <header class="top">
      <button class="icon-btn" type="button" :aria-label="t('common.back')" @click="back"><Icon name="back" /></button>
      <span class="log-mark" aria-hidden="true"><Icon name="log" /></span>
    </header>
    <div v-if="log" class="log-cols">
      <div class="log-main">
        <section class="card log-title">
          <span :class="['lvl', 'lg', log.level]" role="img" :aria-label="t(LEVEL_LABEL[log.level])"><Icon :name="LEVEL_ICON[log.level]" /></span>
          <div>
            <small>
              <Icon v-if="log.plugin === 'core'" name="house" />
              <span v-else :class="['mono', 'xs', log.plugin]" aria-hidden="true">{{ log.plugin.charAt(0).toUpperCase() }}</span>
              {{ pluginTitle(log.plugin) }} · <time :datetime="new Date(log.time).toISOString()">{{ detailTime(log.time) }}</time>
            </small>
            <h1>{{ log.message }}</h1>
          </div>
        </section>
        <section class="card">
          <dl class="log-fields">
            <div v-for="f in rows" :key="f.label">
              <dt><Icon :name="f.icon" />{{ f.label }}</dt>
              <dd>
                <RouterLink v-if="f.label === t('logs.integration')" :to="{ name: 'logs', query: { plugin: log.plugin } }">{{ f.value }}</RouterLink>
                <code v-else-if="f.code">{{ f.value }}</code>
                <template v-else>{{ f.value }}</template>
              </dd>
            </div>
          </dl>
        </section>
        <section v-if="log.related.length" class="card">
          <h2><Icon name="ext" />{{ t('logs.related') }}</h2>
          <LogList :logs="log.related" />
        </section>
      </div>
      <section class="card log-raw">
        <h2>
          <Icon name="cpu" />{{ t('logs.raw') }}
          <span class="pill">{{ bytes(text) }} B</span>
          <button class="icon-btn" type="button" :aria-label="copied ? t('common.copied') : t('common.copy')" @click="copy">
            <Icon :name="copied ? 'check' : 'copy'" />
          </button>
        </h2>
        <pre>{{ text }}</pre>
        <span class="sr" role="status">{{ copied ? t('common.copied') : '' }}</span>
      </section>
    </div>
    <div v-else-if="missing" class="empty small" role="img" :aria-label="t('common.notFound')"><Icon name="log" /></div>
  </main>
</template>
