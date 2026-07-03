import { createPinia } from 'pinia'
import { createApp } from 'vue'
import App from './App.vue'
import router from './router'
import './styles/global.css'
import { loadServerTimeZone } from './utils/time'

void loadServerTimeZone().finally(() => {
  createApp(App).use(createPinia()).use(router).mount('#app')
})
