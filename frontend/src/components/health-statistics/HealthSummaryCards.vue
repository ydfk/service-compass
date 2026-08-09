<script setup lang="ts">
import { NCard } from 'naive-ui'
import type { HealthSummary } from '../../api/healthStatistics'

const props = defineProps<{
  summary: HealthSummary
  rangeDays: number
}>()

function percent(value?: number | null) {
  return value == null ? '—' : `${value.toFixed(2)}%`
}

function duration(seconds: number) {
  if (seconds < 60) return `${seconds} 秒`
  if (seconds < 3600) return `${Math.round(seconds / 60)} 分钟`
  if (seconds < 86_400) return `${(seconds / 3600).toFixed(1)} 小时`
  return `${(seconds / 86_400).toFixed(1)} 天`
}
</script>

<template>
  <div class="summary-grid">
    <NCard title="健康率">
      <strong class="success">{{ percent(props.summary.availability_percent) }}</strong>
      <span>{{ props.summary.data_days }} / {{ props.rangeDays }} 天有数据</span>
    </NCard>
    <NCard title="故障率">
      <strong class="danger">{{ percent(props.summary.fault_rate_percent) }}</strong>
      <span>{{ props.summary.down_count }} 次故障检查</span>
    </NCard>
    <NCard title="当前在线">
      <strong>{{ props.summary.online_service_count }} / {{ props.summary.service_count }}</strong>
      <span>{{ props.summary.monitor_count }} 个有效监控</span>
    </NCard>
    <NCard title="故障次数">
      <strong>{{ props.summary.incident_count }}</strong>
      <span>从正常或未知进入离线</span>
    </NCard>
    <NCard title="估算故障时长">
      <strong>{{ duration(props.summary.estimated_downtime_seconds) }}</strong>
      <span>按各监控检查周期累计</span>
    </NCard>
    <NCard title="平均延迟">
      <strong>{{ props.summary.avg_latency_ms == null ? '—' : `${Math.round(props.summary.avg_latency_ms)} ms` }}</strong>
      <span>仅统计含延迟的检查</span>
    </NCard>
  </div>
</template>

<style scoped>
.summary-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(11.5rem, 1fr));
  gap: 0.8rem;
}

.summary-grid strong {
  display: block;
  margin-bottom: 0.35rem;
  font-family: "IBM Plex Mono", monospace;
  font-size: 1.7rem;
  line-height: 1;
}

.summary-grid span {
  color: var(--sc-muted);
  font-size: 0.74rem;
}

.success {
  color: var(--sc-success);
}

.danger {
  color: #fb7185;
}
</style>
