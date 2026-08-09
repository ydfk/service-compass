<script setup lang="ts">
import { HeartRateMonitor } from '@vicons/tabler'
import { NIcon, NTag } from 'naive-ui'
import type { HealthGroup } from '../../api/healthStatistics'
import StatusBadge from '../StatusBadge.vue'
import HealthTimeline from './HealthTimeline.vue'

const props = defineProps<{
  group: HealthGroup
  rangeDays: number
}>()

function percent(value?: number | null) {
  return value == null ? '—' : `${value.toFixed(2)}%`
}

function duration(seconds: number) {
  if (seconds < 60) return `${seconds}s`
  if (seconds < 3600) return `${Math.round(seconds / 60)}m`
  if (seconds < 86_400) return `${(seconds / 3600).toFixed(1)}h`
  return `${(seconds / 86_400).toFixed(1)}d`
}
</script>

<template>
  <section class="group-section">
    <header class="group-header">
      <div>
        <h3>{{ props.group.name }}</h3>
        <span>{{ props.group.summary.service_count }} 个服务 · {{ props.group.summary.monitor_count }} 个监控</span>
      </div>
      <div class="group-health">
        <span>健康率</span>
        <strong>{{ percent(props.group.summary.availability_percent) }}</strong>
      </div>
    </header>

    <div class="service-list">
      <article v-for="service in props.group.services" :key="service.id" class="service-row">
        <div class="service-identity">
          <div class="service-icon">
            <img v-if="service.icon_value" :src="service.icon_value" alt="" />
            <NIcon v-else :component="HeartRateMonitor" />
          </div>
          <div>
            <strong>{{ service.name }}</strong>
            <span>{{ service.monitor_count }} 个监控 · 覆盖 {{ service.coverage_days }}/{{ props.rangeDays }} 天</span>
          </div>
        </div>
        <div class="current-state">
          <span>当前</span>
          <StatusBadge :status="service.current_status" />
        </div>
        <div class="metric">
          <span>健康率</span>
          <strong>{{ percent(service.metrics.availability_percent) }}</strong>
        </div>
        <div class="metric">
          <span>故障率</span>
          <strong :class="{ danger: (service.metrics.fault_rate_percent ?? 0) > 0 }">
            {{ percent(service.metrics.fault_rate_percent) }}
          </strong>
        </div>
        <div class="metric">
          <span>故障</span>
          <strong>{{ service.metrics.incident_count }} 次 · {{ duration(service.metrics.estimated_downtime_seconds) }}</strong>
        </div>
        <HealthTimeline class="service-timeline" :points="service.daily" />
        <NTag v-if="service.metrics.check_count === 0" class="no-data" size="small" :bordered="false">等待统计数据</NTag>
      </article>
    </div>
  </section>
</template>

<style scoped>
.group-section {
  overflow: hidden;
  border: 1px solid var(--sc-border);
  border-radius: 1rem;
  background: var(--sc-card);
}

.group-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 1rem;
  padding: 1rem 1.1rem;
  border-bottom: 1px solid var(--sc-border);
}

.group-header h3 {
  margin: 0 0 0.2rem;
  font-size: 1rem;
}

.group-header span,
.service-identity span,
.metric span,
.current-state > span {
  color: var(--sc-muted);
  font-size: 0.7rem;
}

.group-health {
  display: grid;
  justify-items: end;
}

.group-health strong {
  color: var(--sc-success);
  font-family: "IBM Plex Mono", monospace;
  font-size: 1.15rem;
}

.service-list {
  display: grid;
}

.service-row {
  position: relative;
  display: grid;
  grid-template-columns: minmax(12rem, 1.2fr) 5.5rem 6rem 6rem 8rem minmax(15rem, 2fr);
  align-items: center;
  gap: 1rem;
  min-width: 0;
  padding: 0.9rem 1.1rem;
}

.service-row + .service-row {
  border-top: 1px solid var(--sc-border);
}

.service-identity {
  display: flex;
  align-items: center;
  gap: 0.7rem;
  min-width: 0;
}

.service-identity > div:last-child {
  display: grid;
  min-width: 0;
}

.service-identity strong {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.service-icon {
  display: grid;
  width: 2.25rem;
  height: 2.25rem;
  flex: 0 0 auto;
  place-items: center;
  overflow: hidden;
  border: 1px solid var(--sc-border);
  border-radius: 0.6rem;
  background: var(--sc-icon-bg);
  color: var(--sc-accent);
  font-size: 1.15rem;
}

.service-icon img {
  width: 1.6rem;
  height: 1.6rem;
  object-fit: contain;
}

.current-state,
.metric {
  display: grid;
  gap: 0.2rem;
}

.metric strong {
  font-family: "IBM Plex Mono", monospace;
  font-size: 0.78rem;
  white-space: nowrap;
}

.danger {
  color: #fb7185;
}

.service-timeline {
  min-width: 0;
}

.no-data {
  position: absolute;
  right: 1.1rem;
  bottom: 0.55rem;
}

@media (max-width: 1180px) {
  .service-row {
    grid-template-columns: minmax(12rem, 1fr) 5.5rem repeat(3, 6rem);
  }

  .service-timeline {
    grid-column: 1 / -1;
  }
}

@media (max-width: 700px) {
  .service-row {
    grid-template-columns: 1fr 1fr;
    gap: 0.75rem;
  }

  .service-identity,
  .service-timeline {
    grid-column: 1 / -1;
  }

  .current-state {
    justify-items: start;
  }

  .metric:last-of-type {
    grid-column: 1 / -1;
  }
}
</style>
