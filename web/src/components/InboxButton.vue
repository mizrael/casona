<script setup lang="ts">
import Icon from './Icon.vue'
import { t } from '../i18n'
import { live } from '../live'
</script>

<template>
  <RouterLink class="icon-btn inbox-btn" :to="{ name: 'inbox' }" :aria-label="t('nav.inbox', { n: live.notices })">
    <Icon name="inbox" /><b class="badge" aria-hidden="true">{{ live.notices > 9 ? '9+' : live.notices }}</b>
  </RouterLink>
</template>
