<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api } from '../api/client'
import Icon from '../components/Icon.vue'
import TrustRow from '../components/TrustRow.vue'
import { locale, t } from '../i18n'
import { ageDays, installError, loadJobs, pollFlow, running as isRunning, SEVERITY, shortDigest, sourceHost, stages, type FlowView, type Scan } from '../installer'
import { pluginTitle } from '../integrations'
import { useInventory } from '../inventory'

const route = useRoute()
const router = useRouter()
const flowId = computed(() => String(route.params.flow))
const flow = ref<FlowView | null>(null)
const trustSite = ref(false)
const trustAuthor = ref(false)
const showSource = ref(false)
const viewer = ref<HTMLDialogElement>()
const composeText = computed(() => (flow.value?.compose ? JSON.stringify(flow.value.compose, null, 2) : ''))
const error = ref('')
const missing = ref(false)
let gone = false
const { load } = useInventory()

const host = computed(() => sourceHost(flow.value?.source))
const update = computed(() => flow.value?.kind === 'update')
const running = computed(() => (flow.value ? isRunning(flow.value) : false))
const ended = computed(() => flow.value?.status === 'failed' || flow.value?.status === 'expired')
const MARK_ICON = { wait: 'clock', run: 'auto', ok: 'check' } as const
const STAGE_ICON = { 'install.download': 'download', 'install.scan': 'shield', 'install.start': 'play' } as const
const scan = ref<Scan | null>(null)
const scanned = computed(() => (scan.value?.result === 'scanned' ? scan.value : null))
const database = computed(() => scan.value?.db ?? null)
const age = computed(() => ageDays(database.value?.built))
const built = computed(() =>
  database.value?.built ? new Date(database.value.built).toLocaleDateString(locale.value, { day: 'numeric', month: 'short' }) : '',
)
const tiles = computed(() =>
  scanned.value
    ? [
        { n: scanned.value.critical, key: 'install.critical' as const, cls: '' },
        { n: scanned.value.high, key: 'install.high' as const, cls: 'hi' },
        { n: scanned.value.medium, key: 'install.medium' as const, cls: 'med' },
        { n: scanned.value.low, key: 'install.low' as const, cls: 'lo' },
      ]
    : [],
)

async function follow() {
  const result = await pollFlow(flowId.value, () => gone, (view) => {
    flow.value = view
  })
  if (gone) return
  void loadJobs()
  if (!result) {
    missing.value = true
    return
  }
  flow.value = result
  if (result.status === 'findings') scan.value = result.scan
  if (result.status === 'done') {
    await load()
    await router.replace({ name: 'integration', params: { id: result.id } })
  } else if (result.status === 'failed') {
    error.value = installError(result.code)
  }
}

onMounted(follow)
onBeforeUnmount(() => {
  gone = true
})

async function install() {
  error.value = ''
  const { data, error: failed } = await api.POST('/plugins/install/{flow}', {
    params: { path: { flow: flowId.value } },
    body: { trust_site: trustSite.value, trust_author: trustAuthor.value },
  })
  if (!data) {
    error.value = installError(failed)
    return
  }
  flow.value = data
  void loadJobs()
  await follow()
}

async function anyway() {
  error.value = ''
  const { data } = await api.POST('/plugins/install/{flow}/accept', { params: { path: { flow: flowId.value } } })
  if (!data) {
    error.value = t('common.error')
    return
  }
  flow.value = data
  void loadJobs()
  await follow()
}

async function cancel() {
  await api.DELETE('/plugins/install/{flow}', { params: { path: { flow: flowId.value } } })
  void loadJobs()
  await router.replace({ name: 'integrations' })
}

async function again() {
  const source = flow.value?.source
  if (!source) return
  error.value = ''
  const { data, error: failed } = await api.POST('/plugins/install', { body: { url: source } })
  if (!data) {
    error.value = installError(failed)
    return
  }
  await api.DELETE('/plugins/install/{flow}', { params: { path: { flow: flowId.value } } })
  scan.value = null
  await router.replace({ name: 'integration-install', params: { flow: data.flow } })
  flow.value = data
  void loadJobs()
}
</script>

<template>
  <main class="app narrow">
    <template v-if="flow && running">
      <header class="top">
        <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
        <h1><span :class="['mono', flow.id]" aria-hidden="true">{{ pluginTitle(flow.id).charAt(0) }}</span>{{ t('install.checking') }}</h1>
      </header>
      <section class="card">
        <ul class="events checks" role="status">
          <li v-for="s in stages(flow)" :key="s.key">
            <span :class="['ico', s.mark]"><Icon :name="MARK_ICON[s.mark]" /></span>
            <span class="muted"><Icon :name="STAGE_ICON[s.key]" /></span>
            <span class="grow">{{ t(s.key) }}<span v-if="s.percent !== null" class="stage-bar"><i :style="{ width: `${s.percent}%` }"></i></span></span>
            <span v-if="s.percent !== null" class="pct">{{ s.percent }}%</span>
          </li>
        </ul>
      </section>
    </template>
    <template v-else-if="flow && ended">
      <header class="top">
        <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
        <h1><span :class="['mono', flow.id]" aria-hidden="true">{{ pluginTitle(flow.id).charAt(0) }}</span>{{ pluginTitle(flow.id) }}</h1>
      </header>
      <div class="empty small warnbig" role="img" :aria-label="t('install.expiredShort')"><Icon name="warn" /></div>
      <p class="error" role="alert">{{ flow.status === 'failed' ? installError(flow.code) : t('install.expired') }}</p>
      <div class="actions two">
        <button class="btn secondary" type="button" @click="cancel">{{ t('common.close') }}</button>
        <button v-if="flow.source" class="btn" type="button" @click="again"><Icon name="shield" />{{ t('install.checkAgain') }}</button>
      </div>
    </template>
    <template v-else-if="scan">
      <header class="top">
        <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
        <h1>
          <span :class="['mono', flow?.id]" aria-hidden="true">{{ pluginTitle(flow?.id ?? '').charAt(0) }}</span>{{ t(scanned ? 'install.findings' : 'install.notScanned') }}
        </h1>
      </header>
      <section v-if="scanned" class="card">
        <div class="stats four">
          <div v-for="tile in tiles" :key="tile.key" :class="['stat', tile.cls]"><b>{{ tile.n }}</b><span>{{ t(tile.key) }}</span></div>
        </div>
        <div class="row fixrow">
          <span class="ico fixok"><Icon name="check" /></span><span class="name">{{ t('install.fixable') }}</span><span class="val">{{ scanned.fixable }}</span>
        </div>
        <div class="used vulns">
          <div v-for="v in scanned.top" :key="`${v.id}-${v.package}`" class="row">
            <span class="name">
              <a v-if="v.url" class="vid" :href="v.url" target="_blank" rel="noopener noreferrer">{{ v.id }}<Icon name="ext" /></a>
              <span v-else class="vid plain">{{ v.id }}</span>
              <small class="src">{{ v.package }} {{ v.version }}<template v-if="v.fixed_in"> → {{ v.fixed_in }}</template></small>
            </span>
            <span :class="['pill', 'sev', SEVERITY[v.severity].cls]">{{ t(SEVERITY[v.severity].key) }}</span>
          </div>
        </div>
      </section>
      <template v-else>
        <div class="empty small warnbig" role="img" :aria-label="t('install.notScanned')"><Icon name="warn" /></div>
        <section class="card">
          <div class="row">
            <span class="ico"><Icon name="shield" /></span>
            <span class="name"><Icon name="clock" /> <span class="ver">{{ built || '—' }}</span></span>
            <span v-if="age !== null" class="pill sev h">{{ t('install.days', { n: age }) }}</span>
          </div>
        </section>
      </template>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions two">
        <button class="btn secondary" type="button" :disabled="running" @click="cancel">{{ t('common.cancel') }}</button>
        <button class="btn danger fill" type="button" :disabled="running" @click="anyway">
          <template v-if="running"><Icon name="auto" class="spin" />{{ t('common.working') }}</template>
          <template v-else>{{ t(update ? 'install.updateAnyway' : 'install.anyway') }}</template>
        </button>
      </div>
    </template>
    <template v-else-if="flow">
      <header class="top">
        <RouterLink class="icon-btn" :to="update ? { name: 'integration', params: { id: flow.id } } : { name: 'integration-add' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
        <h1>{{ t(update ? 'install.update' : 'install.install') }}</h1>
      </header>
      <div class="install-hero">
        <span :class="['mono', 'lg', flow.id]" aria-hidden="true">{{ pluginTitle(flow.id).charAt(0) }}</span>
        <span class="name">{{ pluginTitle(flow.id) }}</span>
      </div>
      <section class="card">
        <button class="row source" type="button" :title="flow.source ?? ''" :aria-expanded="showSource" @click="showSource = !showSource">
          <span class="ico"><Icon name="globe" /></span>
          <span class="name">{{ host }}<small v-if="showSource" class="src">{{ flow.source }}</small></span>
        </button>
        <div class="row">
          <span class="ico"><Icon name="box" /></span>
          <span class="name">{{ flow.image }}<small class="src">{{ shortDigest(flow.digest) }}</small></span>
        </div>
        <button v-if="composeText" class="row source" type="button" aria-haspopup="dialog" @click="viewer?.showModal()">
          <span class="ico"><Icon name="file" /></span><span class="name">{{ t('install.view') }}</span><span class="chev"><Icon name="next" /></span>
        </button>
        <div class="facts">
          <span class="pill"><Icon name="cpu" />0.5</span>
          <span class="pill"><Icon name="gauge" />384 MB</span>
          <span class="pill" :aria-label="t('install.hardened')"><Icon name="shield" /></span>
        </div>
      </section>
      <dialog ref="viewer" class="card compose-view" aria-labelledby="compose-title">
        <h2 id="compose-title">{{ pluginTitle(flow.id) }}</h2>
        <pre>{{ composeText }}</pre>
        <button class="btn secondary block" type="button" autofocus @click="viewer?.close()">{{ t('common.close') }}</button>
      </dialog>
      <template v-if="!update">
        <TrustRow icon="globe" :label="t('install.trustSite')" :value="host" :on="trustSite" :disabled="flow.status !== 'confirm'" @toggle="trustSite = !trustSite" />
        <TrustRow icon="user" :label="t('install.trustAuthor')" :value="flow.publisher ?? ''" :on="trustAuthor" :disabled="flow.status !== 'confirm'" @toggle="trustAuthor = !trustAuthor" />
      </template>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button class="btn block" type="button" :disabled="(!update && !(trustSite && trustAuthor)) || flow.status !== 'confirm'" @click="install">
          <template v-if="running"><Icon name="auto" class="spin" />{{ t('common.working') }}</template>
          <template v-else>{{ t('install.continue') }}<Icon name="next" /></template>
        </button>
      </div>
    </template>
    <template v-else-if="missing">
      <header class="top">
        <RouterLink class="icon-btn" :to="{ name: 'integrations' }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
        <h1>{{ t('install.install') }}</h1>
      </header>
      <p class="error" role="alert">{{ t('install.expired') }}</p>
    </template>
  </main>
</template>
