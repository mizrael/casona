<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { recognitionError, useRecognition } from '../recognition'

const router = useRouter()
const { status, busy, error, refresh, save, pick } = useRecognition()
const stages = ['speech', 'route', 'validate'] as const
const languages = [
  { value: null, label: 'recognition.auto' },
  { value: 'en', label: 'recognition.english' },
  { value: 'it', label: 'recognition.italian' },
] as const
const detect = ref(false)
const restored = ref(false)

onMounted(async () => {
  await refresh()
  restored.value = !!status.value?.settings.origin && !status.value.approved
})

async function next() {
  if (!status.value || status.value.managed || busy.value) return
  const body = status.value.settings
  const problem = recognitionError(body)
  error.value = problem ? t(problem) : ''
  if (problem) return
  if (!detect.value) {
    detect.value = true
    return
  }
  if (await save(body)) router.push({ name: 'system' })
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'system' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1><Icon name="wave" />{{ t('title.recognition') }}</h1>
      <span v-if="status && !status.managed && status.settings.origin" :class="['sdot', { bad: !status.online }]" role="img" :aria-label="t(status.online ? 'common.online' : 'common.offline')"></span>
    </header>
    <form v-if="status" @submit.prevent="next">
      <section v-if="status.managed" class="card health">
        <div :class="['done-mark', { bad: !status.online }]"><Icon :name="status.online ? 'check' : 'err'" size="xl" /></div>
        <h2 role="status">{{ t(status.online ? 'common.online' : 'common.offline') }}</h2>
        <div class="actions">
          <button type="button" class="btn" :class="{ secondary: status.online }" :disabled="!!busy" @click="refresh">
            <Icon name="auto" :class="{ spin: busy === 'refresh' }" />{{ t(busy === 'refresh' ? 'recognition.refreshing' : 'recognition.refresh') }}
          </button>
          <RouterLink v-if="!status.online" class="icon-btn" :to="{ name: 'logs', query: { plugin: 'assistant' } }" :aria-label="t('common.openLog')"><Icon name="log" /></RouterLink>
        </div>
      </section>
      <template v-else>
        <nav class="steps" :aria-label="t('common.steps')">
          <span :class="detect ? 'done' : 'now'" :aria-current="detect ? undefined : 'step'"><Icon :name="detect ? 'check' : 'globe'" />1</span>
          <span :class="{ now: detect }" :aria-current="detect ? 'step' : undefined"><Icon name="auto" />2</span>
        </nav>
        <div v-if="restored" class="note" role="status"><Icon name="shield" />{{ t('recognition.approve') }}</div>
      </template>
      <div v-if="status.managed || detect" role="group" aria-labelledby="language">
        <h3 id="language"><Icon name="auto" />{{ t('recognition.language') }}</h3>
        <button v-for="lang in languages" :key="lang.label" type="button" class="choice" :aria-pressed="(status.settings.language ?? null) === lang.value" :disabled="!!busy" @click="pick(lang.value)">
          <span class="ico"><Icon :name="lang.value ? 'lock' : 'auto'" /></span>
          <span>{{ t(lang.label) }}<small v-if="!lang.value">EN · IT</small></span>
          <Icon v-if="(status.settings.language ?? null) === lang.value" class="val" name="check" />
        </button>
      </div>
      <template v-else>
        <div class="field">
          <label for="origin"><Icon name="lock" />{{ t('recognition.origin') }}</label>
          <input id="origin" v-model.trim="status.settings.origin" type="url" placeholder="https://" maxlength="512" autocomplete="off" />
        </div>
        <div class="field">
          <label for="ip"><Icon name="globe" />{{ t('address.lanIp') }}</label>
          <input id="ip" v-model.trim="status.settings.ip" inputmode="decimal" maxlength="15" autocomplete="off" />
        </div>
      </template>
      <p class="error" role="alert">{{ error }}</p>
      <table v-if="status.managed || !detect" class="card">
        <thead><tr><th>ms</th><th>p50</th><th>p95</th></tr></thead>
        <tbody>
          <tr v-for="stage in stages" :key="stage">
            <th scope="row">{{ t(`recognition.${stage}`) }}</th>
            <td>{{ status[stage]?.p50 ?? '–' }}</td>
            <td>{{ status[stage]?.p95 ?? '–' }}</td>
          </tr>
        </tbody>
      </table>
      <div v-if="!status.managed" class="actions">
        <button v-if="detect" type="button" class="btn secondary" :aria-label="t('common.back')" :disabled="!!busy" @click="detect = false; error = ''"><Icon name="back" /></button>
        <button class="btn block" :disabled="!!busy"><Icon :name="detect ? 'check' : 'arrow'" />{{ t(detect ? 'common.save' : 'common.next') }}</button>
      </div>
    </form>
    <p v-else class="error" role="alert">{{ error }}</p>
  </main>
</template>

<style scoped>
.health { display: flex; flex-direction: column; align-items: center; gap: 10px; margin-bottom: 18px; }
.health h2 { font-size: 22px; margin: 0; }
.health .actions { width: 100%; margin-top: 8px; }
.health .btn { flex: 1; }
.done-mark { width: 84px; height: 84px; margin: 0; }
.done-mark.bad { background: #fbecea; color: #a3251a; }
.choice[aria-pressed="true"] .ico { background: var(--accent-soft); color: var(--accent); }
.val { color: var(--ok); }
table { width: 100%; text-align: right; font-variant-numeric: tabular-nums; border-spacing: 0 6px; }
th:first-child { text-align: left; }
thead { color: var(--muted); }
</style>
