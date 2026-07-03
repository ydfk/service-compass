const STORAGE_KEY = 'service-compass-time-zone'

let appTimeZone = firstValidTimeZone(
  localStorage.getItem(STORAGE_KEY),
  Intl.DateTimeFormat().resolvedOptions().timeZone,
  'UTC',
)

export async function loadServerTimeZone() {
  try {
    const response = await fetch('/api/health')
    if (!response.ok) return
    const payload = (await response.json()) as { timezone?: string }
    setAppTimeZone(payload.timezone)
  } catch {
    // 页面启动阶段不阻断渲染，后续会使用浏览器时区兜底。
  }
}

export function setAppTimeZone(value?: string | null) {
  const timeZone = validTimeZone(value)
  if (!timeZone) return
  appTimeZone = timeZone
  localStorage.setItem(STORAGE_KEY, timeZone)
}

export function currentAppTimeZone() {
  return appTimeZone
}

export function formatDateTime(value?: string | null) {
  return formatDate(value, {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
}

export function formatTimeOnly(value?: string | null) {
  return formatDate(value, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
}

function formatDate(value: string | null | undefined, options: Intl.DateTimeFormatOptions) {
  if (!value) return '—'
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return value
  return new Intl.DateTimeFormat('zh-CN', {
    ...options,
    timeZone: appTimeZone,
  })
    .format(date)
    .replaceAll('/', '-')
}

function firstValidTimeZone(...values: Array<string | null | undefined>) {
  for (const value of values) {
    const timeZone = validTimeZone(value)
    if (timeZone) return timeZone
  }
  return 'UTC'
}

function validTimeZone(value?: string | null) {
  const timeZone = value?.trim()
  if (!timeZone) return null
  try {
    new Intl.DateTimeFormat('zh-CN', { timeZone }).format(new Date())
    return timeZone
  } catch {
    return null
  }
}
