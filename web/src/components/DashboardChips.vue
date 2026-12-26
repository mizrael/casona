<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { t } from '../i18n'
import { others } from '../layout'

const props = defineProps<{ current: number | null }>()
const nav = ref<HTMLElement>()

watch(
  () => [props.current, others().length],
  async () => {
    await nextTick()
    nav.value?.querySelector('[aria-current="page"]')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  },
  { immediate: true },
)
</script>

<template>
  <nav ref="nav" class="dchips" :aria-label="t('nav.dashboards')">
    <RouterLink :to="{ name: 'home' }" :aria-current="current === null ? 'page' : undefined">{{ t('title.home') }}</RouterLink>
    <RouterLink
      v-for="d in others()"
      :key="d.id"
      :to="{ name: 'dashboard', params: { id: d.id } }"
      :aria-current="d.id === current ? 'page' : undefined"
    >
      {{ d.name }}
    </RouterLink>
  </nav>
</template>
