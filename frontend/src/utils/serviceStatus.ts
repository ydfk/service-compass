import type { Monitor, Status } from '../types'

export type ServiceNotificationState = 'enabled' | 'disabled' | 'unavailable'

export function resolveServiceStatus(monitors: Monitor[], serviceId: string): Status {
  const related = monitors.filter(
    (monitor) =>
      monitor.service_id === serviceId && monitor.enabled && monitor.monitor_type !== 'cert',
  )
  if (related.length === 0) return 'unknown'
  return (
    (['down', 'warning', 'unknown', 'up'] as Status[]).find((status) =>
      related.some((monitor) => monitor.current_status === status),
    ) || 'unknown'
  )
}

export function resolveServiceNotificationState(
  monitors: Monitor[],
  serviceId: string,
): ServiceNotificationState {
  const related = monitors.filter((monitor) => monitor.service_id === serviceId && monitor.enabled)
  if (related.length === 0) return 'unavailable'
  return related.some((monitor) => monitor.notify_enabled) ? 'enabled' : 'disabled'
}
