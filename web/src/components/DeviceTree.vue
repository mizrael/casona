<script setup lang="ts">
import type { deviceTree } from '../deviceTree'
import { t } from '../i18n'
import { deviceHealth } from '../integrations'
import { roomIcon } from '../rooms'
import Icon from './Icon.vue'
import StatusDot from './StatusDot.vue'

defineProps<{ branches: ReturnType<typeof deviceTree>['branches']; details?: boolean }>()
</script>

<template>
  <div v-for="branch in branches" :key="branch.root.device.id" class="device-branch">
    <RouterLink
      v-for="(row, index) in [branch.root, ...branch.children]"
      :key="row.device.id"
      :class="['row', { child: index > 0, context: !index && branch.context, off: !row.device.enabled }]"
      :to="{ name: 'device', params: { id: row.device.id } }"
    >
      <span class="ico"><Icon :name="row.icon" /></span>
      <span class="name">
        {{ row.device.name }}
        <small v-if="details && (index || !branch.context)" class="where">
          <Icon v-if="row.room" :name="roomIcon(row.room)" />{{ row.room?.name ?? t('rooms.none') }} · {{ t(row.type) }}
        </small>
      </span>
      <StatusDot v-if="index || !branch.context" :health="deviceHealth(row.device)" />
      <span class="chev"><Icon name="next" /></span>
    </RouterLink>
  </div>
</template>
