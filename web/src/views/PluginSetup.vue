<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Entry, type FoundItem } from '../api/client'
import Icon from '../components/Icon.vue'
import SchemaForm from '../components/SchemaForm.vue'
import { foundForm } from '../found'
import { entityIcon, formatState } from '../kinds'
import { live } from '../live'
import { roomIcon } from '../rooms'

const route = useRoute()
const router = useRouter()
const plugin = computed(() => String(route.params.id))
const foundId = computed(() => (typeof route.query.found === 'string' ? Number(route.query.found) : null))
const found = ref<FoundItem | null>(null)
const schema = ref<Record<string, unknown> | null>(null)
const flow = ref<string | null>(null)
const done = ref<Entry | null>(null)
const room = ref('')
const busy = ref(false)
const error = ref('')
const title = computed(() => plugin.value.charAt(0).toUpperCase() + plugin.value.slice(1))
const added = computed(() => (done.value ? [...live.devices.values()].filter((d) => d.entry === done.value?.id) : []))
const pills = computed(() =>
  [...live.entities.values()]
    .filter((e) => e.available && added.value.some((d) => d.id === e.device) && e.kind !== 'button' && e.kind !== 'camera')
    .slice(0, 3),
)
const rooms = computed(() =>
  [...new Set([...live.devices.values()].map((d) => d.room).filter((r): r is string => !!r))].sort().slice(0, 4),
)

onMounted(async () => {
  const [plugins, list] = await Promise.all([api.GET('/plugins'), foundId.value === null ? null : api.GET('/found')])
  const setup = plugins.data?.find((p) => p.id === plugin.value)?.setup ?? null
  found.value = list?.data?.find((f) => f.id === foundId.value && f.plugin === plugin.value) ?? null
  schema.value = setup && found.value ? foundForm(setup, found.value.prefill) : setup
})

async function submit(data: Record<string, unknown>) {
  busy.value = true
  error.value = ''
  const result = flow.value
    ? await api.POST('/setup/{flow}', { params: { path: { flow: flow.value } }, body: { data } })
    : await api.POST('/plugins/{id}/setup', {
        params: { path: { id: plugin.value } },
        body: { data, found: found.value?.id ?? null, address: found.value?.address ?? null },
      })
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

async function finish() {
  busy.value = true
  error.value = ''
  try {
    if (room.value) {
      const results = await Promise.all(
        added.value.map((d) => api.PATCH('/devices/{id}', { params: { path: { id: d.id } }, body: { room: room.value } })),
      )
      const failed = results.find((r) => !r.response.ok)
      if (failed) {
        error.value = errorText(failed.error)
        return
      }
    }
    await router.push({ name: found.value ? 'plugins' : 'home' })
  } catch {
    error.value = 'Error'
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink v-if="!done" class="icon-btn" :to="{ name: found ? 'plugins' : 'plugin-add' }" aria-label="Back">
        <Icon name="back" />
      </RouterLink>
      <h1>{{ done ? (added[0]?.name ?? done.title) : title }}</h1>
    </header>
    <template v-if="done">
      <div class="done-mark"><Icon name="check" size="xl" /></div>
      <section v-if="added.length && (pills.length || rooms.length)" class="card">
        <div v-if="pills.length" class="pills">
          <span v-for="e in pills" :key="e.id" class="pill"><Icon :name="entityIcon(e)" />{{ formatState(e) }}</span>
        </div>
        <template v-if="rooms.length">
          <h2><Icon name="house" />Room</h2>
          <div class="rooms-pick" role="group" aria-label="Rooms">
            <button v-for="r in rooms" :key="r" type="button" :aria-pressed="room === r" @click="room = room === r ? '' : r">
              <Icon :name="roomIcon(r)" />{{ r }}
            </button>
          </div>
        </template>
      </section>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button class="btn block" type="button" :disabled="busy" @click="finish"><Icon name="check" />Done</button>
      </div>
    </template>
    <template v-else-if="schema">
      <section v-if="found" class="card found-head">
        <div class="row">
          <span class="mono" aria-hidden="true">{{ title.charAt(0) }}</span>
          <span class="name">{{ found.name }}<small>{{ found.address }}</small></span>
          <span class="pill ok" role="img" aria-label="Found"><Icon name="wifi" /></span>
        </div>
      </section>
      <div v-else class="center setup-mark"><span class="mono lg" aria-hidden="true">{{ title.charAt(0) }}</span></div>
      <SchemaForm :key="flow ?? 'first'" :schema="schema" :busy="busy" @submit="submit">
        <p class="error" role="alert">{{ error }}</p>
      </SchemaForm>
    </template>
  </main>
</template>
