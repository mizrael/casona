<script setup lang="ts">
import type { deviceTree } from '../deviceTree'
import { t } from '../i18n'
import { deviceHealth } from '../integrations'
import HealthText from './HealthText.vue'
import Icon from './Icon.vue'

defineProps<{ branches: ReturnType<typeof deviceTree>['branches']; details?: boolean }>()
</script>

<template>
  <div v-for="branch in branches" :key="branch.root.device.id" class="device-branch">
    <RouterLink
      v-for="(row, index) in [branch.root, ...branch.children]"
      :key="row.device.id"
      :class="['row', { child: index > 0, context: !index && branch.context, off: !row.device.enabled, details }]"
      :to="{ name: 'device', params: { id: row.device.id } }"
    >
      <span class="ico"><Icon :name="row.icon" /></span>
      <span class="name">
        {{ row.device.name }}
        <small v-if="details && (index || !branch.context)" class="where">{{ row.room?.name ?? t('rooms.none') }}</small>
      </span>
      <template v-if="details">
        <span class="col">{{ index || !branch.context ? row.room?.name ?? t('rooms.none') : '' }}</span>
        <span class="col">{{ index || !branch.context ? t(row.type) : '' }}</span>
      </template>
      <span class="state"><HealthText v-if="index || !branch.context" :health="deviceHealth(row.device)" /></span>
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </div>
</template>

<style scoped>
.col { display: none; color: var(--muted); min-width: 0; overflow-wrap: anywhere; }
.state { text-align: right; }
@media (min-width: 900px) {
  .row.details { display: grid; grid-template-columns: 44px minmax(0, 1.4fr) minmax(0, 1fr) minmax(0, 1fr) 150px 24px; }
  .row.details.child { margin-left: 0; }
  .row.details.child::before, .row.details.child::after { display: none; }
  .details.child .ico { transform: translateX(28px); }
  .details.child .name { padding-left: 28px; }
  .details .col { display: block; }
  .details .where { display: none; }
}
</style>
