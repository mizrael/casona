<script setup lang="ts">
import { computed, reactive, watch } from 'vue'
import { t } from '../i18n'
import { dataFrom, fieldsFrom } from '../schemaForm'
import Icon from './Icon.vue'

const props = defineProps<{ schema: Record<string, unknown>; busy: boolean }>()
const emit = defineEmits<{ submit: [Record<string, unknown>] }>()
const fields = computed(() => fieldsFrom(props.schema))
const values = reactive<Record<string, string | number | boolean>>({})

watch(
  fields,
  (list) => {
    for (const k of Object.keys(values)) delete values[k]
    for (const f of list) values[f.key] = f.initial
  },
  { immediate: true },
)

function submit() {
  emit('submit', dataFrom(fields.value, values))
}
</script>

<template>
  <form @submit.prevent="submit">
    <div v-for="f in fields" :key="f.key" class="field">
      <label :for="`f-${f.key}`"><Icon :name="f.icon" />{{ f.label }}</label>
      <select v-if="f.type === 'select'" :id="`f-${f.key}`" v-model="values[f.key]" :required="f.required">
        <option v-for="o in f.options" :key="o" :value="o">{{ o }}</option>
      </select>
      <input v-else-if="f.type === 'boolean'" :id="`f-${f.key}`" v-model="values[f.key]" type="checkbox" class="check" />
      <input
        v-else
        :id="`f-${f.key}`"
        v-model="values[f.key]"
        :type="f.type === 'password' ? 'password' : f.type === 'text' ? 'text' : 'number'"
        :step="f.type === 'integer' ? 1 : 'any'"
        :required="f.required"
        autocomplete="off"
        autocapitalize="none"
        spellcheck="false"
      />
    </div>
    <slot />
    <div class="actions">
      <button class="btn block" :disabled="busy">{{ t('common.next') }}<Icon name="next" /></button>
    </div>
  </form>
</template>
