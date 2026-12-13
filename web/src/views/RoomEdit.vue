<script setup lang="ts">
import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import Icon from '../components/Icon.vue'
import RoomForm from '../components/RoomForm.vue'
import { t } from '../i18n'
import { layout } from '../layout'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const isNew = computed(() => route.name === 'room-new')
const room = computed(() => layout.rooms.find((r) => String(r.id) === route.params.id))
usePageTitle(() => room.value?.name)
const done = () => router.push({ name: 'rooms' })
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'rooms' }" :aria-label="t('common.close')"><Icon name="x" /></RouterLink>
      <h1 v-if="isNew"><Icon name="plus" /><span class="sr">{{ t('title.newRoom') }}</span></h1>
      <h1 v-else>{{ room?.name ?? '' }}</h1>
    </header>
    <RoomForm v-if="isNew" @saved="done" />
    <RoomForm v-else-if="room" :key="room.id" :room="room" @saved="done" @deleted="done" />
    <div v-else-if="layout.loaded" class="empty" role="img" :aria-label="t('common.notFound')"><Icon name="x" /></div>
  </main>
</template>
