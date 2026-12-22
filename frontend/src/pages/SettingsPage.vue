<script setup lang="ts">
import { DeviceFloppy, Fingerprint, Key, Trash } from '@vicons/tabler'
import {
  NAlert,
  NButton,
  NCard,
  NForm,
  NFormItem,
  NIcon,
  NInput,
  NInputNumber,
  NPopconfirm,
  useMessage,
} from 'naive-ui'
import { onMounted, reactive, ref } from 'vue'
import { api } from '../api/client'
import {
  browserSupportsPasskeys,
  passkeyErrorMessage,
  registerPasskey,
  type PasskeyOverview,
} from '../api/passkeys'
import { settingsApi } from '../api/settings'
import { useAuthStore } from '../stores/auth'
import { formatDateTime, setAppTimeZone } from '../utils/time'

const retentionDays = ref(30)
const logRetentionDays = ref(30)
const monitorChecksMaxPerMonitor = ref(2000)
const certExpiryWarningDays = ref(30)
const notificationCooldownSec = ref(300)
const notificationFailureThreshold = ref(2)
const notificationGroupBurstLimit = ref(3)
const notificationGroupBurstWindowSec = ref(120)
const notificationHttpAggregationWindowSec = ref(120)
const notificationHttpAggregationThreshold = ref(2)
const dashboardRefreshIntervalSec = ref(30)
const anonymousAccessCidrs = ref('')
const serverTimeZone = ref('UTC')
const credentials = reactive({ current_password: '', username: '', new_password: '' })
const passkeys = ref<PasskeyOverview | null>(null)
const passkeyName = ref('我的设备')
const passkeyLoading = ref(false)
const message = useMessage()
const auth = useAuthStore()

async function save() {
  try {
    await settingsApi.update({
      retention_days: retentionDays.value,
      log_retention_days: logRetentionDays.value,
      monitor_checks_max_per_monitor: monitorChecksMaxPerMonitor.value,
      cert_expiry_warning_days: certExpiryWarningDays.value,
      notification_cooldown_sec: notificationCooldownSec.value,
      notification_failure_threshold: notificationFailureThreshold.value,
      notification_group_burst_limit: notificationGroupBurstLimit.value,
      notification_group_burst_window_sec: notificationGroupBurstWindowSec.value,
      notification_http_aggregation_window_sec: notificationHttpAggregationWindowSec.value,
      notification_http_aggregation_threshold: notificationHttpAggregationThreshold.value,
      dashboard_refresh_interval_sec: dashboardRefreshIntervalSec.value,
      anonymous_access_cidrs: anonymousAccessCidrs.value,
    })
    message.success('设置已保存')
  } catch (error) {
    message.error(error instanceof Error ? error.message : '设置保存失败')
  }
}

async function updateCredentials() {
  try {
    await api('/api/auth/credentials', { method: 'PUT', body: JSON.stringify(credentials) })
    message.success('账号已修改，请重新登录')
    auth.clear()
    window.location.assign('/login')
  } catch (error) {
    message.error(error instanceof Error ? error.message : '账号修改失败')
  }
}

async function loadPasskeys() {
  passkeys.value = await api<PasskeyOverview>('/api/auth/passkeys')
}

async function addPasskey() {
  passkeyLoading.value = true
  try {
    await registerPasskey(passkeyName.value.trim())
    await loadPasskeys()
    message.success('Passkey 已注册')
  } catch (error) {
    message.error(passkeyErrorMessage(error, 'Passkey 注册失败'))
  } finally {
    passkeyLoading.value = false
  }
}

async function removePasskey(id: string) {
  try {
    await api(`/api/auth/passkeys/${encodeURIComponent(id)}`, { method: 'DELETE' })
    await loadPasskeys()
    message.success('Passkey 已删除')
  } catch (error) {
    message.error(error instanceof Error ? error.message : 'Passkey 删除失败')
  }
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
  notificationHttpAggregationWindowSec.value = settings.notification_http_aggregation_window_sec
  notificationHttpAggregationThreshold.value = settings.notification_http_aggregation_threshold
  dashboardRefreshIntervalSec.value = settings.dashboard_refresh_interval_sec
  anonymousAccessCidrs.value = settings.anonymous_access_cidrs
  serverTimeZone.value = settings.timezone || 'UTC'
  setAppTimeZone(settings.timezone)
  credentials.username = auth.username || (await api<{ username: string }>('/api/auth/me')).username
  await loadPasskeys()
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
      <NFormItem label="HTTP 通知聚合窗口（秒）">
        <NInputNumber v-model:value="notificationHttpAggregationWindowSec" :min="0" :max="3600" />
        <template #feedback>默认 120 秒。窗口内恢复则静默取消；设为 0 可关闭聚合并恢复即时通知。</template>
      </NFormItem>
      <NFormItem label="HTTP 通知聚合阈值">
        <NInputNumber v-model:value="notificationHttpAggregationThreshold" :min="2" :max="100" />
        <template #feedback>默认 2 个。同一分组达到阈值时，Down 与 Recovery 分别只发送一条聚合通知。</template>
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
    <NCard title="Passkey">
      <NAlert v-if="passkeys && !passkeys.enabled" type="warning" :bordered="false">
        Passkey 尚未启用。请设置公开访问地址 SERVICECOMPASS_WEBAUTHN_ORIGIN 后重启服务。
      </NAlert>
      <template v-else-if="passkeys">
        <div class="passkey-config">
          <span>Origin：{{ passkeys.origin }}</span>
          <span>RP ID：{{ passkeys.rp_id }}</span>
        </div>
        <NAlert v-if="!browserSupportsPasskeys()" type="warning" :bordered="false">
          当前浏览器或访问方式不支持 Passkey，请通过 HTTPS 访问。
        </NAlert>
        <NFormItem label="Passkey 名称">
          <NInput v-model:value="passkeyName" maxlength="80" placeholder="例如：Windows Hello、iPhone" />
        </NFormItem>
        <NButton
          type="primary"
          :loading="passkeyLoading"
          :disabled="!browserSupportsPasskeys() || !passkeyName.trim()"
          @click="addPasskey"
        >
          <template #icon><NIcon :component="Fingerprint" /></template>注册新 Passkey
        </NButton>
        <div v-if="passkeys.credentials.length" class="passkey-list">
          <div v-for="item in passkeys.credentials" :key="item.id" class="passkey-item">
            <div>
              <strong>{{ item.name }}</strong>
              <span>注册：{{ formatDateTime(item.created_at) }}</span>
              <span>最近使用：{{ formatDateTime(item.last_used_at) }}</span>
            </div>
            <NPopconfirm @positive-click="removePasskey(item.id)">
              <template #trigger>
                <NButton quaternary type="error" aria-label="删除 Passkey">
                  <template #icon><NIcon :component="Trash" /></template>
                </NButton>
              </template>
              确认删除这个 Passkey？密码登录仍会保留。
            </NPopconfirm>
          </div>
        </div>
        <p v-else class="empty-passkeys">尚未注册 Passkey。请至少保留密码作为找回方式。</p>
      </template>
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
.passkey-config { display: grid; gap: 0.25rem; margin-bottom: 1rem; color: #8190a5; font-family: "IBM Plex Mono", monospace; font-size: 0.75rem; overflow-wrap: anywhere; }
.passkey-list { display: grid; gap: 0.6rem; margin-top: 1rem; }
.passkey-item { display: flex; align-items: center; justify-content: space-between; gap: 1rem; padding: 0.8rem; border: 1px solid rgb(129 144 165 / 18%); border-radius: 0.65rem; }
.passkey-item div { display: grid; gap: 0.2rem; }
.passkey-item span, .empty-passkeys { color: #8190a5; font-size: 0.78rem; }
.empty-passkeys { margin: 1rem 0 0; }
</style>
