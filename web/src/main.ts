import { createApp } from 'vue'
import App from './App.vue'
import { router } from './router'
import { syncTitle } from './title'
import './styles.css'

syncTitle(
  () => router.currentRoute.value.meta.title,
  (title) => (document.title = title),
)
createApp(App).use(router).mount('#app')
