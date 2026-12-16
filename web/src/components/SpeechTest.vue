<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import type { Schemas } from '../api/client'
import { t, type Key, type Lang } from '../i18n'
import { statusError, transcribe } from '../speech'
import { useMicrophone } from '../useMicrophone'
import Icon from './Icon.vue'
import MicButton from './MicButton.vue'
import MicMeter from './MicMeter.vue'

const props = defineProps<{ online: boolean; language?: Lang | null; disabled: boolean }>()
const emit = defineEmits<{ busy: [value: boolean] }>()
const transcript = ref<Schemas['Transcription']>()
const error = ref<Key>()
const request = shallowRef<AbortController>()
const mic = useMicrophone({
  online: () => props.online,
  disabled: () => props.disabled || !!request.value,
  begin: clear,
  cancel: clear,
  submit,
  fail(problem) { error.value = problem },
})
const notice = computed(() => error.value ?? mic.notice)
watch(() => mic.holding || mic.requesting || !!request.value, (value) => emit('busy', value))
watch(() => props.online, clear)
onMounted(() => window.addEventListener('pagehide', clear))
onBeforeUnmount(() => {
  window.removeEventListener('pagehide', clear)
  clear()
})

function clear() {
  request.value?.abort()
  transcript.value = undefined
  error.value = undefined
}

async function submit(clip: Blob) {
  const controller = new AbortController()
  request.value = controller
  try {
    const { data, response } = await transcribe(clip, controller.signal)
    if (controller.signal.aborted) return
    if (data?.text.trim()) transcript.value = data
    else if (data) error.value = 'voice.unrecognized'
    else error.value = statusError(response.status) ?? 'recognition.failed'
  } catch {
    if (!controller.signal.aborted) error.value = 'recognition.failed'
  } finally {
    request.value = undefined
  }
}
</script>

<template>
  <section class="card test">
    <div class="heading">
      <h2><Icon name="wave" />{{ t('recognition.test') }}</h2>
      <span class="pill">{{ language?.toUpperCase() ?? t('recognition.autoLabel') }} · {{ t('recognition.textOnly') }}</span>
    </div>
    <button v-if="!online" type="button" class="btn secondary block" disabled><Icon name="micoff" />{{ t('common.offline') }}</button>
    <template v-else-if="mic.recording">
      <MicMeter :mic="mic" />
      <div class="actions">
        <button type="button" class="btn block rec"><Icon name="mic" />{{ t('recognition.release') }}</button>
        <button type="button" data-mic-cancel class="icon-btn" :aria-label="t('common.cancel')" @click="mic.stop"><Icon name="x" /></button>
      </div>
    </template>
    <button v-else-if="request" type="button" class="btn block" disabled><Icon name="auto" class="spin" />{{ t('voice.transcribing') }}</button>
    <template v-else>
      <div v-if="notice" class="errbox" role="alert"><Icon :name="mic.available ? 'err' : 'micoff'" />{{ t(notice) }}</div>
      <div v-if="transcript" class="transcript" role="status">
        <span class="pill">{{ transcript.language.toUpperCase() }}</span>
        <span class="pill">{{ t('recognition.noAction') }}</span>
        <p :lang="transcript.language">“{{ transcript.text }}”</p>
      </div>
      <MicButton :mic="mic" label="recognition.hold" :disabled="disabled" />
    </template>
  </section>
</template>

<style scoped>
.test { margin-bottom: 18px; }
.heading { display: flex; align-items: center; gap: 8px; justify-content: space-between; flex-wrap: wrap; margin-bottom: 12px; }
.heading h2 { font-size: 16px; margin: 0; }
.transcript { background: var(--bg); border: 1px solid var(--line); border-radius: 16px; padding: 12px 14px; margin-bottom: 12px; }
.transcript .pill { margin-right: 6px; }
.transcript p { margin: 6px 0 0; font-size: 18px; font-weight: 700; overflow-wrap: anywhere; }
.actions .rec { flex: 1; min-width: 0; padding: 0 10px; background: #a3251a; box-shadow: 0 0 0 6px #fbecea; }
</style>
