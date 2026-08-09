<script setup lang="ts">
import { computed } from 'vue'
import type { DailyHealthPoint } from '../../api/healthStatistics'

const props = defineProps<{
  points: DailyHealthPoint[]
}>()

const trackStyle = computed(() => ({
  gridTemplateColumns: `repeat(${Math.max(props.points.length, 1)}, minmax(2px, 1fr))`,
  minWidth: `${Math.max(260, props.points.length * 3)}px`,
}))
const timelineLabel = computed(() => {
  const first = props.points.at(0)?.date ?? '未知日期'
  const last = props.points.at(-1)?.date ?? '未知日期'
  return `${first} 至 ${last} 每日健康状态`
})

function pointTitle(point: DailyHealthPoint) {
  if (!point.check_count) return `${point.date} · 暂无数据`
  return `${point.date} · 健康率 ${formatPercent(point.availability_percent)} · 故障率 ${formatPercent(point.fault_rate_percent)} · ${point.check_count} 次检查`
}

function formatPercent(value?: number | null) {
  return value == null ? '—' : `${value.toFixed(2)}%`
}
</script>

<template>
  <div class="timeline-wrap">
    <div class="timeline" :style="trackStyle" role="img" :aria-label="timelineLabel">
      <span
        v-for="point in props.points"
        :key="point.date"
        class="day"
        :class="point.status"
        :title="pointTitle(point)"
      />
    </div>
    <div class="timeline-labels">
      <span>{{ props.points.at(0)?.date.slice(5) || '—' }}</span>
      <span>{{ props.points.at(-1)?.date.slice(5) || '—' }}</span>
    </div>
  </div>
</template>

<style scoped>
.timeline-wrap {
  min-width: 0;
  overflow-x: auto;
  scrollbar-width: thin;
}

.timeline {
  display: grid;
  height: 1.25rem;
  gap: 2px;
}

.day {
  min-width: 2px;
  border-radius: 2px;
  background: #52627a;
}

.day.up {
  background: var(--sc-success);
}

.day.down {
  background: #fb7185;
}

.day.warning {
  background: #fbbf24;
}

.day.unknown {
  opacity: 0.35;
}

.timeline-labels {
  display: flex;
  justify-content: space-between;
  margin-top: 0.25rem;
  color: var(--sc-subtle);
  font-family: "IBM Plex Mono", monospace;
  font-size: 0.62rem;
}
</style>
