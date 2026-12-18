<script setup lang="ts">
import { computed } from 'vue'
import { api, errorText } from '../api/client'
import { deviceRows } from '../deviceTree'
import { t } from '../i18n'
import { layout } from '../layout'
import { live } from '../live'
import ConfirmButton from './ConfirmButton.vue'
import Icon from './Icon.vue'

const props = defineProps<{ entry: string; title: string }>()
const emit = defineEmits<{ removed: []; failed: [message: string] }>()
const rows = computed(() => deviceRows([...live.devices.values()].filter((d) => d.entry === props.entry), live.entities.values(), layout.rooms))
const question = computed(() =>
  rows.value.length > 1 ? t('devices.removeCount', { name: props.title, n: rows.value.length }) : t('devices.removeName', { name: props.title }),
)

async function remove() {
  try {
    const { response, error } = await api.DELETE('/entries/{id}', { params: { path: { id: props.entry } } })
    if (response.ok) emit('removed')
    else emit('failed', errorText(error))
  } catch (e) {
    emit('failed', errorText(e))
  }
}
</script>

<template>
  <ConfirmButton big :label="t('common.remove')" :title="question" :confirm="t('common.remove')" @confirm="remove">
    <ul v-if="rows.length">
      <li v-for="r in rows" :key="r.device.id"><Icon :name="r.icon" />{{ r.device.name }}</li>
    </ul>
    <p>{{ t('confirm.connection') }}</p>
  </ConfirmButton>
</template>
