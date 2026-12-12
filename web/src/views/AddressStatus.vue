<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { api, type AddressStatus } from '../api/client'
import { certLabel, SUFFIX } from '../address'
import Icon from '../components/Icon.vue'

const router = useRouter()
const status = ref<AddressStatus | null>(null)

onMounted(async () => {
  const { data } = await api.GET('/address')
  if (data && !data.name) {
    router.replace({ name: 'address-setup', query: { from: 'settings' } })
    return
  }
  status.value = data ?? null
})

const day = (t: number) => new Date(t).toLocaleDateString([], { day: 'numeric', month: 'short' })
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'system' }" aria-label="Back"><Icon name="back" /></RouterLink>
      <h1><Icon name="globe" />Secure address</h1>
    </header>
    <template v-if="status?.name">
      <section class="card">
        <dl class="kv">
          <dt><Icon name="globe" />Name</dt>
          <dd>{{ status.name }}{{ SUFFIX }}<span :class="['sdot', status.ok ? '' : 'bad']" role="img" :aria-label="status.ok ? 'OK' : 'Error'"></span></dd>
          <dt><Icon name="wifi" />IP</dt>
          <dd>{{ status.ip }}</dd>
          <dt><Icon name="lock" />Certificate</dt>
          <dd>{{ status.expires ? certLabel(status.expires, Date.now()) : '–' }}</dd>
          <dt><Icon name="auto" />Renewed</dt>
          <dd>{{ status.issued ? day(status.issued) : '–' }}</dd>
        </dl>
      </section>
      <div class="actions">
        <RouterLink class="btn secondary block" :to="{ name: 'address-setup', query: { from: 'settings' } }"><Icon name="edit" />Change</RouterLink>
      </div>
    </template>
  </main>
</template>
