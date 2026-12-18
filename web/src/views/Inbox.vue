<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { RouterLink, useRouter } from 'vue-router'
import Icon from '../components/Icon.vue'
import { locale, t } from '../i18n'
import { pluginTitle } from '../integrations'
import { live } from '../live'
import { LEVEL_ICON, PAGE, ago, dismissNotification, loadNotifications, noticeText, notifications, type Notification } from '../notifications'
import { isAdmin } from '../session'
import { throttled } from '../throttle'

const router = useRouter()
const page = ref(0)
const loaded = ref(false)
const now = ref(Date.now())
const pages = computed(() => Math.ceil(notifications.value.length / PAGE))
const shown = computed(() => notifications.value.slice(page.value * PAGE, (page.value + 1) * PAGE))
const refresh = throttled(async () => {
  await loadNotifications()
  now.value = Date.now()
}, 1000)

function target(n: Notification): string | null {
  return n.link && router.resolve(n.link).name ? n.link : null
}

function leave() {
  if (window.history.state?.back) router.back()
  else void router.replace('/')
}

onMounted(async () => {
  notifications.value = []
  await loadNotifications()
  loaded.value = true
})
onUnmounted(() => refresh.cancel())
watch(() => live.noticesRevision, () => refresh.schedule())
watch(pages, (n) => {
  if (page.value >= n) page.value = Math.max(0, n - 1)
})
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <button class="icon-btn" type="button" :aria-label="t('common.back')" @click="leave"><Icon name="back" /></button>
      <h1>{{ t('title.inbox') }}</h1>
    </header>
    <div v-if="loaded && notifications.length === 0" class="empty" role="img" :aria-label="t('inbox.empty')"><Icon name="inbox" /></div>
    <div class="inbox">
      <div v-for="n in shown" :key="n.id" class="card row notice">
        <span :class="['lvl', n.level]"><Icon :name="LEVEL_ICON[n.level]" /></span>
        <component :is="target(n) ? RouterLink : 'span'" :to="target(n) ?? undefined" class="name">
          {{ noticeText(n, locale) }}
          <small>
            <span v-if="n.source === 'core'" class="mono xs brand" aria-hidden="true"><Icon name="house" /></span>
            <span v-else :class="['mono', 'xs', n.source]" aria-hidden="true">{{ pluginTitle(n.source).charAt(0) }}</span>
            {{ n.source === 'core' ? 'Casona' : pluginTitle(n.source) }} · {{ ago(n.changed, now, locale) }}
          </small>
        </component>
        <button v-if="isAdmin()" class="icon-btn" type="button" :aria-label="t('inbox.dismiss')" @click="dismissNotification(n.id)"><Icon name="x" /></button>
        <span v-else-if="target(n)" class="chev"><Icon name="next" /></span>
      </div>
    </div>
    <div v-if="pages > 1" class="pager">
      <button class="icon-btn" type="button" :aria-label="t('common.previous')" :disabled="page === 0" @click="page--"><Icon name="up" /></button>
      <span>{{ page + 1 }} / {{ pages }}</span>
      <button class="icon-btn" type="button" :aria-label="t('common.more')" :disabled="page >= pages - 1" @click="page++"><Icon name="down" /></button>
    </div>
  </main>
</template>
