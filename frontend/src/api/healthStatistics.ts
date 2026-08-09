import type { Status } from '../types'
import { api } from './client'

export type HealthRange = '7d' | '15d' | '30d' | '365d'

export interface HealthMetrics {
  check_count: number
  up_count: number
  down_count: number
  warning_count: number
  unknown_count: number
  incident_count: number
  estimated_downtime_seconds: number
  availability_percent?: number | null
  fault_rate_percent?: number | null
  warning_rate_percent?: number | null
  avg_latency_ms?: number | null
}

export interface HealthSummary extends HealthMetrics {
  service_count: number
  monitor_count: number
  online_service_count: number
  down_service_count: number
  warning_service_count: number
  unknown_service_count: number
  data_days: number
}

export interface DailyHealthPoint {
  date: string
  status: Status
  check_count: number
  availability_percent?: number | null
  fault_rate_percent?: number | null
}

export interface HealthService {
  id: string
  name: string
  icon_type: string
  icon_value?: string | null
  current_status: Status
  monitor_count: number
  coverage_days: number
  metrics: HealthMetrics
  daily: DailyHealthPoint[]
}

export interface HealthGroup {
  id: string
  name: string
  summary: HealthSummary
  services: HealthService[]
}

export interface HealthSpace {
  id: string
  name: string
  summary: HealthSummary
  groups: HealthGroup[]
}

export interface HealthStatisticsPayload {
  range: HealthRange
  range_days: number
  from_date: string
  to_date: string
  generated_at: string
  summary: HealthSummary
  spaces: HealthSpace[]
}

export interface HealthStatisticsQuery {
  range: HealthRange
  space_id?: string
  group_id?: string
  signal?: AbortSignal
}

export const healthStatisticsApi = {
  get(query: HealthStatisticsQuery) {
    const search = new URLSearchParams({ range: query.range })
    if (query.space_id) search.set('space_id', query.space_id)
    if (query.group_id) search.set('group_id', query.group_id)
    return api<HealthStatisticsPayload>(`/api/health-statistics?${search}`, {
      signal: query.signal,
    })
  },
}
