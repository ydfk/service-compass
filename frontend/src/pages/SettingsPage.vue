<script setup lang="ts">
import { DeviceFloppy, Key } from '@vicons/tabler'
import {
  NAlert,
  NButton,
  NCard,
  NForm,
  NFormItem,
  NIcon,
  NInput,
  NInputNumber,
  useMessage,
} from 'naive-ui'
import { onMounted, reactive, ref } from 'vue'
import { api } from '../api/client'
import { settingsApi } from '../api/settings'
import { useAuthStore } from '../stores/auth'
import { setAppTimeZone } from '../utils/time'

const retentionDays = ref(30)
const logRetentionDays = ref(30)
const monitorChecksMaxPerMonitor = ref(2000)
const certExpiryWarningDays = ref(30)
const notificationCooldownSec = ref(300)
const notificationFailureThreshold = ref(2)
const notificationGroupBurstLimit = ref(3)
const notificationGroupBurstWindowSec = ref(120)
const dashboardRefreshIntervalSec = ref(30)
const anonymousAccessCidrs = ref('')
const serverTimeZone = ref('UTC')
const credentials = reactive({ current_password: '', username: '', new_password: '' })
const message = useMessage()
const auth = useAuthStore()

async function save() {
  await settingsApi.update({
    retention_days: retentionDays.value,
    log_retention_days: logRetentionDays.value,
    monitor_checks_max_per_monitor: monitorChecksMaxPerMonitor.value,
    cert_expiry_warning_days: certExpiryWarningDays.value,
    notification_cooldown_sec: notificationCooldownSec.value,
    notification_failure_threshold: notificationFailureThreshold.value,
    notification_group_burst_limit: notificationGroupBurstLimit.value,
    notification_group_burst_window_sec: notificationGroupBurstWindowSec.value,
    dashboard_refresh_interval_sec: dashboardRefreshIntervalSec.value,
    anonymous_access_cidrs: anonymousAccessCidrs.value,
  })
  message.success('设置已保存')
}

async function updateCredentials() {
  await api('/api/auth/credentials', { method: 'PUT', body: JSON.stringify(credentials) })
  message.success('账号已修改，请重新登录')
  auth.clear()
  window.location.assign('/login')
}

onMounted(async () => {
  const settings = await settingsApi.get()
  retentionDays.value = settings.retention_days
  logRetentionDays.value = settings.log_retention_days
  monitorChecksMaxPerMonitor.value = settings.monitor_checks_max_per_monitor
  certExpiryWarningDays.value = settings.cert_expiry_warning_days
  notificationCooldownSec.value = settings.notification_cooldown_sec
  notificationFailureThreshold.value = settings.notification_failure_threshold
  notificationGroupBurstLimit.value = settings.notification_group_burst_limit
  notificationGroupBurstWindowSec.value = settings.notification_group_burst_window_sec
  dashboardRefreshIntervalSec.value = settings.dashboard_refresh_interval_sec
  anonymousAccessCidrs.value = settings.anonymous_access_cidrs
  serverTimeZone.value = settings.timezone || 'UTC'
  setAppTimeZone(settings.timezone)
  credentials.username = auth.username || (await api<{ username: string }>('/api/auth/me')).username
})
</script>

<template>
  <header class="page-header"><p>SYSTEM SETTINGS</p><h1>设置</h1><span>管理实例参数与管理员账号。</span></header>
  <div class="settings-grid">
    <NCard title="常规">
      <NFormItem label="检查记录保留天数"><NInputNumber v-model:value="retentionDays" :min="1" :max="365" /></NFormItem>
      <NFormItem label="每个监控最多保留记录数">
        <NInputNumber v-model:value="monitorChecksMaxPerMonitor" :min="100" :max="200000" />
        <template #feedback>同时受保留天数限制；保存后会立即清理并回收数据库空间。</template>
      </NFormItem>
      <NFormItem label="系统日志保留天数"><NInputNumber v-model:value="logRetentionDays" :min="1" :max="365" /></NFormItem>
      <NFormItem label="证书到期提醒提前天数"><NInputNumber v-model:value="certExpiryWarningDays" :min="1" :max="365" /></NFormItem>
      <NFormItem label="通知冷却时间（秒）"><NInputNumber v-model:value="notificationCooldownSec" :min="0" :max="86400" /></NFormItem>
      <NFormItem label="连续失败多少次后通知">
        <NInputNumber v-model:value="notificationFailureThreshold" :min="1" :max="10" />
        <template #feedback>默认 2 次。单次探测失败仍会记录，但不会立即发送 Down。</template>
      </NFormItem>
      <NFormItem label="同分组窗口内最多发送 Down">
        <NInputNumber v-model:value="notificationGroupBurstLimit" :min="0" :max="100" />
        <template #feedback>默认 3 条，设为 0 可关闭告警风暴限流。</template>
      </NFormItem>
      <NFormItem label="同分组告警统计窗口（秒）">
        <NInputNumber v-model:value="notificationGroupBurstWindowSec" :min="10" :max="3600" />
        <template #feedback>默认 120 秒；超过数量上限的同组 Down 不发送，对应恢复也不会发送。</template>
      </NFormItem>
      <NFormItem label="首页自动刷新间隔（秒）"><NInputNumber v-model:value="dashboardRefreshIntervalSec" :min="5" :max="3600" /></NFormItem>
      <NFormItem label="服务端时区">
        <NInput :value="serverTimeZone" readonly />
        <template #feedback>来自容器环境变量 TZ，例如 Asia/Shanghai。页面展示时间会优先使用该时区。</template>
      </NFormItem>
      <NFormItem label="允许匿名访问的内网网段">
        <NInput
          v-model:value="anonymousAccessCidrs"
          type="textarea"
          :autosize="{ minRows: 6, maxRows: 10 }"
          placeholder="每行一个网段，例如 192.168.1.0/24。留空表示所有来源都必须登录。"
        />
      </NFormItem>
      <NButton type="primary" @click="save"><template #icon><NIcon :component="DeviceFloppy" /></template>保存设置</NButton>
    </NCard>
    <NCard title="管理员账号">
      <NForm label-placement="top">
        <NFormItem label="用户名"><NInput v-model:value="credentials.username" autocomplete="username" /></NFormItem>
        <NFormItem label="当前密码"><NInput v-model:value="credentials.current_password" type="password" show-password-on="click" autocomplete="current-password" /></NFormItem>
        <NFormItem label="新密码（至少 6 位）"><NInput v-model:value="credentials.new_password" type="password" show-password-on="click" autocomplete="new-password" /></NFormItem>
        <NButton type="primary" :disabled="!credentials.current_password || credentials.new_password.length < 6" @click="updateCredentials"><template #icon><NIcon :component="Key" /></template>修改并重新登录</NButton>
      </NForm>
    </NCard>
  </div>
  <NAlert type="info" :bordered="false" class="note">非上述网段访问时，首页数据和管理内容都必须登录后查看。通知凭据和加密密钥不会以明文返回前端。</NAlert>
</template>

<style scoped>
.page-header p { margin: 0; color: #5da9ff; font-family: "IBM Plex Mono", monospace; font-size: 0.68rem; letter-spacing: 0.2em; }
.page-header h1 { margin: 0.35rem 0; font-size: 2.1rem; }
.page-header span { color: #75859b; }
.settings-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(18rem, 1fr)); gap: 1rem; max-width: 58rem; margin-top: 1.5rem; }
.note { max-width: 58rem; margin-top: 1rem; }
</style>
