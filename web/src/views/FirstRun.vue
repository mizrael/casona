<script setup lang="ts">
import Icon from '../components/Icon.vue'
import { t } from '../i18n'
</script>

<template>
  <main class="app narrow login">
    <div class="center brand-mark"><Icon name="house" size="xl" /></div>
    <h1 class="center">Casona</h1>
    <div class="split">
      <RouterLink class="tile-btn primary" :to="{ name: 'first-admin' }"><Icon name="user" size="lg" />{{ t('title.createAdmin') }}</RouterLink>
      <RouterLink class="tile-btn" :to="{ name: 'first-restore' }"><Icon name="upload" size="lg" />{{ t('setup.restore') }}</RouterLink>
    </div>
  </main>
</template>
