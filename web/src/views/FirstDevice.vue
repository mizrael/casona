<script setup lang="ts">
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
import { live } from '../live'
</script>

<template>
  <main class="app narrow">
    <header class="top"><h1>{{ t('title.integrations') }}</h1></header>
    <RouterLink v-if="live.found" class="card row" :to="{ name: 'found' }">
      <span class="ico on"><Icon name="wifi" /></span>
      <span class="name">{{ t(live.found === 1 ? 'found.one' : 'found.other', { n: live.found }) }}</span>
      <Icon name="next" />
    </RouterLink>
    <div v-else class="card row">
      <span class="ico"><Icon name="wifi" /></span>
      <span class="name">{{ t('found.empty') }}</span>
    </div>
    <div class="actions">
      <RouterLink :class="['btn', 'block', { secondary: live.found }]" :to="{ name: 'integrations' }">
        <Icon name="plus" />{{ t('setup.manual') }}
      </RouterLink>
    </div>
  </main>
</template>
