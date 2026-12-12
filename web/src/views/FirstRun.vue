<script setup lang="ts">
import Icon from '../components/Icon.vue'
</script>

<template>
  <main class="app narrow login">
    <div class="center brand-mark"><Icon name="house" size="xl" /></div>
    <h1 class="center">Casona</h1>
    <div class="split">
      <RouterLink class="tile-btn primary" :to="{ name: 'first-admin' }"><Icon name="user" size="lg" />Create admin</RouterLink>
      <RouterLink class="tile-btn" :to="{ name: 'first-restore' }"><Icon name="upload" size="lg" />Restore from backup</RouterLink>
    </div>
  </main>
</template>
