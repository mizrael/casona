import { createApp } from 'vue'
import App from './App.vue'
import { t } from './i18n'
import { router } from './router'
import { syncTitle } from './title'
import './styles.css'

syncTitle(
  () => {
    const title = router.currentRoute.value.meta.title
    return title && t(title)
  },
  (title) => (document.title = title),
)
createApp(App).use(router).mount('#app')
