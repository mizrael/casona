<script setup lang="ts">
import { ref, useId } from 'vue'
import Icon from './Icon.vue'
import { t } from '../i18n'
import type { IconName } from '../icons'

defineOptions({ inheritAttrs: false })
withDefaults(
  defineProps<{ label: string; title: string; confirm: string; big?: boolean; icon?: IconName; disabled?: boolean }>(),
  { icon: 'trash' },
)
const emit = defineEmits<{ confirm: [] }>()
const dialog = ref<HTMLDialogElement>()
const id = useId()

function outside(e: MouseEvent) {
  if (e.target === dialog.value) dialog.value?.close()
}

function accept() {
  dialog.value?.close()
  emit('confirm')
}
</script>

<template>
  <button
    v-bind="$attrs"
    type="button"
    :class="big ? 'btn danger' : 'icon-btn'"
    :aria-label="big ? undefined : label"
    aria-haspopup="dialog"
    :disabled="disabled"
    @click="dialog?.showModal()"
  >
    <Icon :name="icon" />
    <template v-if="big">{{ label }}</template>
  </button>
  <dialog ref="dialog" class="confirm" :aria-labelledby="id" @click.stop="outside" @pointerdown.stop>
    <div>
      <h2 :id="id">{{ title }}</h2>
      <slot />
      <div class="actions">
        <button class="btn secondary" type="button" autofocus @click="dialog?.close()">{{ t('common.cancel') }}</button>
        <button class="btn danger" data-armed type="button" @click="accept"><Icon :name="icon" />{{ confirm }}</button>
      </div>
    </div>
  </dialog>
</template>
