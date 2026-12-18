<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { api, errorText, type Entity } from '../api/client'
import { fromBody, idFromName, nameFromId, toBody, type Draft, type DoDraft, type IfDraft, type WhenDraft } from '../automation'
import Choice from '../components/Choice.vue'
import ConfirmButton from '../components/ConfirmButton.vue'
import EntitySelect from '../components/EntitySelect.vue'
import Icon from '../components/Icon.vue'
import Seg from '../components/Seg.vue'
import Stepper from '../components/Stepper.vue'
import { t, type Key } from '../i18n'
import { MODE_ICONS, MODE_LABELS, shortUnit, supportedModes, type Mode, type Thermostat } from '../kinds'
import { live } from '../live'
import type { IconName } from '../icons'
import { usePageTitle } from '../title'

const route = useRoute()
const router = useRouter()
const editId = computed(() => (typeof route.params.id === 'string' ? route.params.id : null))
usePageTitle(() => (editId.value ? nameFromId(editId.value) : undefined))
const step = ref(1)
const error = ref('')
const busy = ref(false)
const eventTypes = ref<string[]>([])
const loaded = ref(false)

const draft = reactive<Draft>({
  name: '',
  enabled: true,
  when: { kind: 'time', at: '07:00' },
  onlyIf: { kind: 'always' },
  act: { kind: 'switch', entity: '', on: true },
})

const all = computed(() => [...live.entities.values()].sort((a, b) => a.name.localeCompare(b.name)))
const of = (...kinds: Entity['kind'][]) => all.value.filter((e) => kinds.includes(e.kind))
const measurable = computed(() => of('sensor', 'thermostat'))
const onoffs = computed(() => of('switch', 'binary'))
const switches = computed(() => of('switch', 'dimmer'))
const thermostats = computed(() => of('thermostat'))
const buttons = computed(() => of('button'))
const first = (list: Entity[]) => list[0]?.id ?? ''

function current(id: string): number {
  const e = live.entities.get(id)
  const v = e?.kind === 'thermostat' ? (e.state as Thermostat | null)?.current : e?.state
  return typeof v === 'number' ? Math.round(v) : 20
}

const WHEN: Record<WhenDraft['kind'], { icon: IconName; label: Key }> = {
  threshold: { icon: 'thermo', label: 'automation.aboveBelow' },
  onoff: { icon: 'power', label: 'automation.onOff' },
  event: { icon: 'bell', label: 'automation.event' },
  time: { icon: 'clock', label: 'automation.time' },
}
const IF: Record<IfDraft['kind'], { icon: IconName; label: Key }> = {
  always: { icon: 'check', label: 'automation.always' },
  between: { icon: 'moon', label: 'automation.between' },
  onoff: { icon: 'power', label: 'automation.onOff' },
}
const DO: Record<DoDraft['kind'], { icon: IconName; label: Key }> = {
  switch: { icon: 'bulb', label: 'automation.switch' },
  mode: { icon: 'flame', label: 'automation.heating' },
  press: { icon: 'hand', label: 'automation.button' },
}

const whenAvailable = computed<Record<WhenDraft['kind'], boolean>>(() => ({
  threshold: measurable.value.length > 0,
  onoff: onoffs.value.length > 0,
  event: eventTypes.value.length > 0,
  time: true,
}))
const doAvailable = computed<Record<DoDraft['kind'], boolean>>(() => ({
  switch: switches.value.length > 0,
  mode: thermostats.value.length > 0,
  press: buttons.value.length > 0,
}))

function pickWhen(kind: WhenDraft['kind']) {
  if (draft.when.kind === kind) return
  if (kind === 'threshold') {
    const entity = first(measurable.value)
    const field = live.entities.get(entity)?.kind === 'thermostat' ? 'current' : null
    draft.when = { kind, entity, field, dir: 'above', value: current(entity) }
  } else if (kind === 'onoff') draft.when = { kind, entity: first(onoffs.value), on: true }
  else if (kind === 'event') draft.when = { kind, type: eventTypes.value[0] ?? '' }
  else draft.when = { kind, at: '07:00' }
}

function thresholdEntity(id: string) {
  if (draft.when.kind !== 'threshold') return
  draft.when.entity = id
  draft.when.field = live.entities.get(id)?.kind === 'thermostat' ? 'current' : null
  draft.when.value = current(id)
}

function pickIf(kind: IfDraft['kind']) {
  if (draft.onlyIf.kind === kind) return
  if (kind === 'between') draft.onlyIf = { kind, after: '22:00', before: '06:00' }
  else if (kind === 'onoff') draft.onlyIf = { kind, entity: first(onoffs.value), on: true }
  else draft.onlyIf = { kind }
}

function pickDo(kind: DoDraft['kind']) {
  if (draft.act.kind === kind) return
  if (kind === 'switch') draft.act = { kind, entity: first(switches.value), on: true }
  else if (kind === 'mode') draft.act = { kind, entity: first(thermostats.value), mode: 'off' }
  else draft.act = { kind, entity: first(buttons.value) }
}

const thresholdUnit = computed(() => {
  if (draft.when.kind !== 'threshold') return ''
  const e = live.entities.get(draft.when.entity)
  return e?.kind === 'thermostat' ? '°' : shortUnit(e?.unit)
})

const whenReady = computed(() => {
  const w = draft.when
  if (w.kind === 'time') return /^\d\d:\d\d$/.test(w.at)
  if (w.kind === 'event') return w.type !== ''
  return w.entity !== ''
})
const ifReady = computed(() => draft.onlyIf.kind !== 'onoff' || draft.onlyIf.entity !== '')
const id = computed(() => editId.value ?? idFromName(draft.name))
const modeSupported = computed(() => {
  const act = draft.act
  return act.kind !== 'mode' || supportedModes(live.entities.get(act.entity)).includes(act.mode)
})
const doReady = computed(() => draft.act.entity !== '' && id.value !== '' && modeSupported.value)

const modeOptions = computed(() =>
  supportedModes(draft.act.kind === 'mode' ? live.entities.get(draft.act.entity) : undefined).map((m) => ({
    value: m,
    label: t(MODE_LABELS[m]),
    icon: MODE_ICONS[m],
  })),
)
const onOff = computed(() => [
  { value: true, label: t('common.on'), icon: 'bulb' as IconName },
  { value: false, label: t('common.off'), icon: 'power' as IconName },
])
const aboveBelow = computed(() => [
  { value: 'above' as const, label: t('automation.above'), icon: 'plus' as IconName },
  { value: 'below' as const, label: t('automation.below'), icon: 'minus' as IconName },
])

onMounted(async () => {
  const [plugins, list] = await Promise.all([api.GET('/plugins'), api.GET('/automations')])
  eventTypes.value = (plugins.data ?? []).flatMap((p) => p.events.map((e) => `${p.id}.${e}`))
  if (editId.value) {
    const found = (list.data ?? []).find((a) => a.id === editId.value)
    const parsed = found ? fromBody(found.id, found) : null
    if (!parsed) {
      router.replace({ name: 'automations' })
      return
    }
    Object.assign(draft, parsed)
  }
  loaded.value = true
})

async function save() {
  busy.value = true
  if (!editId.value) {
    const existing = await api.GET('/automations/{id}', { params: { path: { id: id.value } } })
    if (existing.response.status !== 404) {
      busy.value = false
      error.value = t('automation.nameTaken')
      return
    }
  }
  const { error: e, response } = await api.PUT('/automations/{id}', { params: { path: { id: id.value } }, body: toBody(draft) })
  busy.value = false
  if (!response.ok) {
    error.value = errorText(e)
    return
  }
  router.push({ name: 'automations' })
}

async function remove() {
  if (!editId.value) return
  await api.DELETE('/automations/{id}', { params: { path: { id: editId.value } } })
  router.push({ name: 'automations' })
}

const TITLES: Key[] = ['automation.when', 'automation.onlyIf', 'automation.do']
const STEP_ICONS: IconName[] = ['zap', 'filter', 'play']
</script>

<template>
  <main class="app narrow">
    <header class="top">
      <RouterLink class="icon-btn" :to="{ name: 'automations' }" :aria-label="t('common.close')"><Icon name="x" /></RouterLink>
      <h1>{{ t(TITLES[step - 1]) }}</h1>
    </header>
    <nav class="steps" :aria-label="t('common.steps')">
      <template v-for="(title, i) in TITLES" :key="title">
        <span v-if="i + 1 === step" class="now" aria-current="step"><Icon :name="STEP_ICONS[i]" />{{ t(title) }}</span>
        <button v-else-if="i + 1 < step" type="button" class="done" @click="step = i + 1"><Icon name="check" />{{ t(title) }}</button>
        <span v-else><Icon :name="STEP_ICONS[i]" />{{ t(title) }}</span>
      </template>
    </nav>

    <template v-if="loaded && step === 1">
      <div role="group" :aria-label="t('automation.trigger')">
        <Choice
          v-for="(c, k) in WHEN"
          :key="k"
          :icon="c.icon"
          :label="t(c.label)"
          :pressed="draft.when.kind === k"
          :disabled="!whenAvailable[k]"
          @pick="pickWhen(k)"
        />
      </div>
      <section v-if="draft.when.kind === 'threshold'" class="card panel">
        <EntitySelect :model-value="draft.when.entity" :entities="measurable" :label="t('common.device')" @update:model-value="thresholdEntity" />
        <Seg v-model="draft.when.dir" :options="aboveBelow" :label="t('automation.compare')" small />
        <Stepper v-model="draft.when.value" :unit="thresholdUnit" :label="t('common.value')" />
      </section>
      <section v-else-if="draft.when.kind === 'onoff'" class="card panel">
        <EntitySelect v-model="draft.when.entity" :entities="onoffs" :label="t('common.device')" />
        <Seg v-model="draft.when.on" :options="onOff" :label="t('automation.turns')" small />
      </section>
      <section v-else-if="draft.when.kind === 'event'" class="card panel">
        <div class="field">
          <label for="ev"><Icon name="bell" />{{ t('automation.event') }}</label>
          <select id="ev" v-model="draft.when.type"><option v-for="ev in eventTypes" :key="ev" :value="ev">{{ ev }}</option></select>
        </div>
      </section>
      <section v-else class="card panel">
        <div class="field">
          <label for="at"><Icon name="clock" />{{ t('automation.at') }}</label>
          <input id="at" v-model="draft.when.at" type="time" required />
        </div>
      </section>
      <div class="actions">
        <button class="btn block" type="button" :disabled="!whenReady" @click="step = 2">{{ t('common.next') }}<Icon name="next" /></button>
      </div>
    </template>

    <template v-else-if="loaded && step === 2">
      <div role="group" :aria-label="t('automation.condition')">
        <Choice
          v-for="(c, k) in IF"
          :key="k"
          :icon="c.icon"
          :label="t(c.label)"
          :pressed="draft.onlyIf.kind === k"
          :disabled="k === 'onoff' && onoffs.length === 0"
          @pick="pickIf(k)"
        />
      </div>
      <section v-if="draft.onlyIf.kind === 'between'" class="card panel split">
        <div class="field">
          <label for="from"><Icon name="moon" />{{ t('automation.from') }}</label>
          <input id="from" v-model="draft.onlyIf.after" type="time" required />
        </div>
        <div class="field">
          <label for="to"><Icon name="clock" />{{ t('automation.to') }}</label>
          <input id="to" v-model="draft.onlyIf.before" type="time" required />
        </div>
      </section>
      <section v-else-if="draft.onlyIf.kind === 'onoff'" class="card panel">
        <EntitySelect v-model="draft.onlyIf.entity" :entities="onoffs" :label="t('common.device')" />
        <Seg v-model="draft.onlyIf.on" :options="onOff" :label="t('automation.is')" small />
      </section>
      <div class="actions">
        <button class="btn secondary" type="button" :aria-label="t('common.back')" @click="step = 1"><Icon name="back" /></button>
        <button class="btn block" type="button" :disabled="!ifReady" @click="step = 3">{{ t('common.next') }}<Icon name="next" /></button>
      </div>
    </template>

    <form v-else-if="loaded" @submit.prevent="save">
      <div role="group" :aria-label="t('automation.action')">
        <Choice
          v-for="(c, k) in DO"
          :key="k"
          :icon="c.icon"
          :label="t(c.label)"
          :pressed="draft.act.kind === k"
          :disabled="!doAvailable[k]"
          @pick="pickDo(k)"
        />
      </div>
      <section class="card panel">
        <template v-if="draft.act.kind === 'switch'">
          <EntitySelect v-model="draft.act.entity" :entities="switches" :label="t('common.device')" />
          <Seg v-model="draft.act.on" :options="onOff" :label="t('automation.turn')" small />
        </template>
        <template v-else-if="draft.act.kind === 'mode'">
          <EntitySelect v-model="draft.act.entity" :entities="thermostats" :label="t('common.device')" />
          <Seg v-model="(draft.act.mode as Mode)" :options="modeOptions" :label="t('automation.mode')" />
        </template>
        <EntitySelect v-else v-model="draft.act.entity" :entities="buttons" :label="t('common.device')" />
      </section>
      <div class="field name-field">
        <label for="name"><Icon name="zap" />{{ t('common.name') }}</label>
        <input v-if="!editId" id="name" v-model="draft.name" maxlength="64" required autocomplete="off" />
        <input v-else id="name" :value="nameFromId(editId)" disabled />
      </div>
      <p class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <button class="btn secondary" type="button" :aria-label="t('common.back')" @click="step = 2"><Icon name="back" /></button>
        <button class="btn block" :disabled="!doReady || busy"><Icon name="check" />{{ t('common.save') }}</button>
      </div>
      <div v-if="editId" class="center delete-row">
        <ConfirmButton :label="t('common.delete')" :title="t('confirm.delete', { name: editId ? nameFromId(editId) : '' })" :confirm="t('common.delete')" big @confirm="remove"><p>{{ t('confirm.automation') }}</p></ConfirmButton>
      </div>
    </form>
  </main>
</template>
