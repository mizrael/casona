<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute } from 'vue-router'
import { api, errorText, type Entry } from '../api/client'
import Icon from '../components/Icon.vue'
import SchemaForm from '../components/SchemaForm.vue'

const route = useRoute()
const plugin = computed(() => String(route.params.id))
const schema = ref<Record<string, unknown> | null>(null)
const flow = ref<string | null>(null)
const done = ref<Entry | null>(null)
const busy = ref(false)
const error = ref('')
const title = computed(() => plugin.value.charAt(0).toUpperCase() + plugin.value.slice(1))

onMounted(async () => {
  const { data } = await api.GET('/plugins')
  schema.value = data?.find((p) => p.id === plugin.value)?.setup ?? null
})

async function submit(data: Record<string, unknown>) {
  busy.value = true
  error.value = ''
  const result = flow.value
    ? await api.POST('/setup/{flow}', { params: { path: { flow: flow.value } }, body: { data } })
    : await api.POST('/plugins/{id}/setup', { params: { path: { id: plugin.value } }, body: { data } })
  busy.value = false
  if (!result.data) {
    error.value = result.response.status === 504 ? 'No answer' : errorText(result.error)
    return
  }
  if (result.data.type === 'form') {
    flow.value = result.data.flow
    schema.value = result.data.schema
  } else {
    done.value = result.data.entry
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: done ? 'plugins' : 'plugin-add' }" :aria-label="done ? 'Close' : 'Back'">
        <Icon :name="done ? 'x' : 'back'" />
      </RouterLink>
      <h1>{{ done ? done.title : title }}</h1>
    </header>
    <template v-if="done">
      <div class="done-mark"><Icon name="check" size="xl" /></div>
      <div class="actions"><RouterLink class="btn block" :to="{ name: 'home' }"><Icon name="house" />Done</RouterLink></div>
    </template>
    <template v-else-if="schema">
      <div class="center setup-mark"><span class="mono lg" aria-hidden="true">{{ title.charAt(0) }}</span></div>
      <SchemaForm :key="flow ?? 'first'" :schema="schema" :busy="busy" @submit="submit">
        <p class="error" role="alert">{{ error }}</p>
      </SchemaForm>
    </template>
  </main>
</template>
