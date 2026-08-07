import { api } from './client'

export interface SettingsPayload {
  retention_days: number
  log_retention_days: number
  monitor_checks_max_per_monitor: number
  cert_expiry_warning_days: number
  notification_cooldown_sec: number
  notification_failure_threshold: number
  notification_group_burst_limit: number
  notification_group_burst_window_sec: number
  notification_http_aggregation_window_sec: number
  notification_http_aggregation_threshold: number
  dashboard_refresh_interval_sec: number
  anonymous_access_cidrs: string
  timezone?: string
}

export const settingsApi = {
  get: () => api<SettingsPayload>('/api/settings'),
  update: (input: SettingsPayload) =>
    api<SettingsPayload>('/api/settings', {
      method: 'PUT',
      body: JSON.stringify(input),
    }),
}
