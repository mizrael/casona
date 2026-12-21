<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api, type PluginInfo } from '../api/client'
import Icon from '../components/Icon.vue'
import { locale, t } from '../i18n'
import { builtIn, httpsParts, installed, loadInstaller, shortDigest } from '../installer'
import { pluginTitle } from '../integrations'
import { usePageTitle } from '../title'

const route = useRoute()
const id = computed(() => String(route.params.id))
usePageTitle(() => `${pluginTitle(id.value)} · ${t('info.info')}`)
const plugin = ref<PluginInfo | null>(null)
const showDigest = ref(false)

onMounted(async () => {
  const [{ data }] = await Promise.all([api.GET('/plugins'), loadInstaller()])
  plugin.value = data?.find((p) => p.id === id.value) ?? null
})

const install = computed(() => installed.value?.get(id.value) ?? null)
const homepage = computed(() => httpsParts(plugin.value?.homepage))
const source = computed(() => httpsParts(install.value?.source))
const installedOn = computed(() =>
  install.value?.installed_at == null
    ? null
    : new Date(install.value.installed_at).toLocaleDateString(locale.value, { day: 'numeric', month: 'short', year: 'numeric' }),
)
const removable = computed(() => !!install.value || builtIn.value.has(id.value))
const about = computed(() => !!(plugin.value?.author || plugin.value?.license || homepage.value))
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'integration', params: { id } }" :aria-label="t('common.back')"><Icon name="back" /></RouterLink>
      <h1>{{ t('info.info') }}</h1>
    </header>
    <div class="install-hero info-hero">
      <span :class="['mono', 'lg', id]" aria-hidden="true">{{ pluginTitle(id).charAt(0) }}</span>
      <span class="name">{{ pluginTitle(id) }}</span>
      <bdi v-if="plugin?.version" class="ver" dir="auto">{{ plugin.version }}</bdi>
    </div>
    <section v-if="about" class="card info-card">
      <div v-if="plugin?.author" class="row" :aria-label="t('info.author')">
        <span class="ico"><Icon name="user" /></span><span class="name"><bdi dir="auto">{{ plugin.author }}</bdi></span>
      </div>
      <div v-if="plugin?.license" class="row" :aria-label="t('info.license')">
        <span class="ico"><Icon name="file" /></span><span class="name lic">{{ plugin.license }}</span>
      </div>
      <a v-if="homepage" class="row" :href="homepage.href" target="_blank" rel="noopener noreferrer" :aria-label="`${t('info.homepage')}: ${homepage.host}${homepage.path}`">
        <span class="ico"><Icon name="house" /></span>
        <span class="name link">{{ homepage.host }}<small v-if="homepage.path" class="src">{{ homepage.path }}</small></span>
        <span class="chev"><Icon name="ext" /></span>
      </a>
    </section>
    <section v-if="install" class="card info-card" :aria-label="t('info.installedFrom')">
      <h3 class="log-head"><Icon name="shield" />{{ t('info.installedFrom') }}</h3>
      <div v-if="source" class="row" :aria-label="t('info.website')">
        <span class="ico"><Icon name="globe" /></span>
        <span class="name">{{ source.host }}<small v-if="source.path" class="src">{{ source.path }}</small></span>
      </div>
      <div v-if="install.publisher" class="row" :aria-label="t('info.publisher')">
        <span class="ico"><Icon name="shield" /></span>
        <span class="name">{{ install.publisher }}<small v-if="install.repository" class="src">{{ install.repository }}</small></span>
      </div>
      <button class="row source" type="button" :aria-label="t('info.digest')" :aria-expanded="showDigest" @click="showDigest = !showDigest">
        <span class="ico"><Icon name="box" /></span>
        <span class="name"><span class="src">{{ showDigest ? install.digest : shortDigest(install.digest) }}</span></span>
      </button>
      <div v-if="installedOn" class="row" :aria-label="t('info.installedOn')">
        <span class="ico"><Icon name="download" /></span><span class="name">{{ installedOn }}</span>
      </div>
    </section>
    <div v-if="removable" class="actions">
      <RouterLink class="btn danger block" :to="{ name: 'integration-uninstall', params: { id } }"><Icon name="trash" />{{ t('install.uninstall') }}</RouterLink>
    </div>
  </main>
</template>
