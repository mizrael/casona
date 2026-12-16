<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { describeAction, useAssistant } from '../assistant'
import { inLanguage, t } from '../i18n'
import { useMicrophone } from '../useMicrophone'
import Icon from './Icon.vue'
import MicButton from './MicButton.vue'
import MicMeter from './MicMeter.vue'

const { online, busy, reply, error, pending, remaining, refresh, submit, reset } = useAssistant()
const sheet = ref<HTMLDialogElement>()
const text = ref('')
const mic = useMicrophone({
  online: () => online.value,
  disabled: () => !!busy.value || !!pending.value,
  begin: open,
  cancel: close,
  submit,
  fail(problem) {
    if (sheet.value?.open && !busy.value && !reply.value) error.value = problem
  },
})
const notice = computed(() => error.value ?? (reply.value ? undefined : mic.notice))
const lang = computed(() => reply.value?.language)
const actions = computed(() => reply.value?.actions.map((action) => describeAction(action, lang.value)))
const success = computed(() => reply.value?.outcome === 'ok' && !error.value)
let statusTimer: ReturnType<typeof setInterval>
onMounted(() => {
  void refresh()
  statusTimer = setInterval(refresh, 30000)
})

onBeforeUnmount(() => {
  clearInterval(statusTimer)
  close()
})

function close() {
  mic.stop()
  reset()
  text.value = ''
  sheet.value?.close()
}

function open() {
  reset()
  if (!sheet.value?.open) sheet.value?.showModal()
}

function typeCommand() {
  mic.stop()
  void submit(text.value)
}
</script>

<template>
  <button class="btn fab mic-fab" type="button" :aria-label="mic.available ? t('voice.hold') : t('logs.command')" aria-haspopup="dialog" :disabled="!!busy" v-on="mic.press" @click="!$event.detail && !mic.holding && !busy && open()">
    <Icon :name="mic.available ? 'mic' : 'micoff'" size="lg" />
  </button>
  <dialog ref="sheet" class="sheet" :aria-label="t('voice.title')" @cancel.prevent="close">
    <button data-mic-cancel class="icon-btn voice-close" :class="{ target: mic.recording }" type="button" :aria-label="t(mic.recording || pending ? 'common.cancel' : 'common.close')" @click="close"><Icon name="x" /></button>
    <div aria-live="polite">
      <MicMeter v-if="mic.recording" :mic="mic">
        <div class="bigmic rec" role="img" :aria-label="t('voice.recording')"><Icon name="mic" size="xl" /></div>
      </MicMeter>
      <template v-else-if="busy">
        <div class="bigmic busy" role="status" :aria-label="t(busy)"><Icon name="wave" size="xl" /></div>
        <div class="said">…</div>
      </template>
      <template v-else>
        <div v-if="reply || (!notice && mic.state === 'granted')" class="badges">
          <span v-if="!reply" class="pill ok"><Icon name="check" />{{ t('voice.ready') }}</span>
          <span v-if="lang" class="pill">{{ lang.toUpperCase() }}</span>
          <span v-if="pending" class="pill"><Icon name="shield" /></span>
        </div>
        <div v-if="reply?.text" class="said" :lang="lang ?? undefined">“{{ reply.text }}”</div>
        <div v-if="notice" class="errbox" role="alert" :lang="lang ?? undefined">
          <Icon :name="notice === 'voice.expired' ? 'clock' : !mic.available ? 'micoff' : 'err'" />
          {{ inLanguage(notice, lang) }}
        </div>
        <div v-if="!reply && (!mic.available || !notice)" :class="['bigmic', mic.available ? 'ready' : 'off']"><Icon :name="mic.available ? 'mic' : 'micoff'" size="xl" /></div>
        <section v-if="pending || success" :class="['card', success ? 'done' : 'confirm']" :lang="lang ?? undefined">
          <div v-for="(action, i) in actions" :key="i" class="row">
            <span class="ico"><Icon :name="action.icon" /></span>
            <span class="name">{{ action.name }}<small>{{ action.detail }}</small></span>
            <strong>{{ action.command }}</strong>
            <span v-if="success" class="ico check" role="img" :aria-label="inLanguage('common.done', lang)"><Icon name="check" /></span>
          </div>
        </section>
      </template>
    </div>
    <template v-if="pending">
      <div class="timer" role="timer">
        <div class="bar"><span :style="{ flex: remaining }"></span><span class="off" :style="{ flex: 30 - remaining }"></span></div>
        {{ remaining }} s
      </div>
      <div class="actions">
        <button type="button" class="btn secondary" @click="close"><Icon name="x" />{{ t('common.cancel') }}</button>
        <button type="button" class="btn" @click="submit()"><Icon name="check" />{{ t('voice.confirm') }}</button>
      </div>
    </template>
    <template v-else-if="!mic.recording && !busy">
      <MicButton :mic="mic" :label="reply ? 'voice.again' : 'voice.hold'" :secondary="success" />
      <form v-if="!reply || mic.state !== 'granted'" class="copy" @submit.prevent="typeCommand">
        <div class="field">
          <label class="sr" for="voice-text">{{ t('logs.command') }}</label>
          <input id="voice-text" v-model="text" autocomplete="off" maxlength="1024" :placeholder="t('logs.command')" required />
        </div>
        <button class="icon-btn" :disabled="!text.trim()" :aria-label="t('voice.send')"><Icon name="arrow" /></button>
      </form>
    </template>
  </dialog>
</template>

<style scoped>
.mic-fab { touch-action: none; user-select: none; -webkit-touch-callout: none; }
.mic-fab { width: 72px; height: 72px; background: var(--ink); box-shadow: 0 8px 20px #0004; }
@media (max-width: 899px) {
  .mic-fab { left: 50%; transform: translateX(-50%); }
  .solo .mic-fab { bottom: 20px; }
}
.sheet { width: 100%; max-width: 560px; max-height: 95dvh; margin: auto auto 0; border: 0; border-radius: 28px 28px 0 0; color: var(--ink); padding: 20px 20px max(40px, env(safe-area-inset-bottom)); overflow-wrap: anywhere; }
.sheet::backdrop { background: #f6f2eca6; backdrop-filter: blur(2px); }
@media (min-width: 900px) {
  .sheet { margin: auto; border-radius: 28px; padding: 28px; }
}
.voice-close { position: absolute; top: 14px; right: 14px; background: var(--bg); }
.voice-close.target { background: #fbecea; color: #a3251a; box-shadow: 0 0 0 4px #f6d9d5; }
.errbox { margin-right: 56px; }
.badges { display: flex; gap: 4px; align-items: center; justify-content: center; min-height: 48px; }
.bigmic { width: 132px; height: 132px; border-radius: 50%; border: 0; display: grid; place-items: center; margin: 28px auto; color: white; }
.rec { background: #a3251a; box-shadow: 0 0 0 14px #f6d9d5, 0 0 0 28px #fbecea; }
.bigmic.off { background: #e3dbd0; color: var(--muted); }
.bigmic.ready { background: var(--accent); box-shadow: 0 0 0 12px var(--accent-soft); }
.busy, .copy button { background: var(--accent); color: white; }
@media (prefers-reduced-motion: no-preference) {
  .busy { animation: pulse 1.2s ease-in-out infinite; }
}
@keyframes pulse { 50% { box-shadow: 0 0 0 16px var(--accent-soft); } }
.said { font-size: 24px; font-weight: 800; text-align: center; margin: 8px 0 16px; }
.timer { padding-top: 12px; text-align: center; font-weight: 800; font-variant-numeric: tabular-nums; color: var(--muted); }
.bar { height: 6px; margin-bottom: 8px; }
.done { background: var(--ok-soft); }
.check { background: var(--ok); color: white; }
.confirm { border: 3px solid var(--accent); }
.row strong { max-width: 40%; text-align: right; }
.actions .btn { padding: 0 10px; }
.sheet :deep(.hold), .copy { margin-top: 18px; }
.copy .field { flex: 1; min-width: 0; margin: 0; }
.copy button:disabled { opacity: .55; }
</style>
