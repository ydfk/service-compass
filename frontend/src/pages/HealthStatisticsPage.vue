<script setup lang="ts">
import { NAlert, NEmpty, NSpin } from 'naive-ui'
import HealthGroupSection from '../components/health-statistics/HealthGroupSection.vue'
import HealthStatisticsFilters from '../components/health-statistics/HealthStatisticsFilters.vue'
import HealthSummaryCards from '../components/health-statistics/HealthSummaryCards.vue'
import { useHealthStatistics } from '../composables/useHealthStatistics'

const { range, spaceId, groupId, spaces, availableGroups, payload, loading, error, refresh } =
  useHealthStatistics()
</script>

<template>
  <main class="health-page">
    <header class="page-header">
      <p>HEALTH ANALYTICS</p>
      <h1>服务健康统计</h1>
      <span>按空间和分组查看长期在线率、故障率与每日健康趋势。</span>
    </header>

    <HealthStatisticsFilters
      v-model:range="range"
      v-model:space-id="spaceId"
      v-model:group-id="groupId"
      :spaces="spaces"
      :groups="availableGroups"
      :loading="loading"
      @refresh="refresh"
    />

    <NAlert v-if="error" type="error" :title="error" />

    <NSpin :show="loading">
      <template v-if="payload">
        <HealthSummaryCards :summary="payload.summary" :range-days="payload.range_days" />

        <NAlert class="definition-note" type="info" :bordered="false">
          健康率按实际检查样本计算；灰色日期代表没有数据，不会被当作在线。故障时长按各监控检查周期估算，多个监控会分别累计。
        </NAlert>

        <div v-if="payload.spaces.length" class="space-list">
          <section v-for="space in payload.spaces" :key="space.id" class="space-section">
            <header class="space-header">
              <div>
                <span>SPACE</span>
                <h2>{{ space.name }}</h2>
              </div>
              <p>
                {{ space.summary.online_service_count }}/{{ space.summary.service_count }} 当前在线
                · 健康率 {{ space.summary.availability_percent == null ? '—' : `${space.summary.availability_percent.toFixed(2)}%` }}
              </p>
            </header>
            <div class="group-list">
              <HealthGroupSection
                v-for="group in space.groups"
                :key="group.id"
                :group="group"
                :range-days="payload.range_days"
              />
            </div>
          </section>
        </div>
        <NEmpty v-else description="当前筛选范围内没有已启用的服务" />
      </template>
    </NSpin>
  </main>
</template>

<style scoped>
.health-page {
  display: grid;
  gap: 1.25rem;
}

.page-header p,
.space-header span {
  margin: 0;
  color: var(--sc-accent);
  font-family: "IBM Plex Mono", monospace;
  font-size: 0.66rem;
  letter-spacing: 0.18em;
}

.page-header h1 {
  margin: 0.35rem 0;
  font-size: clamp(1.8rem, 4vw, 2.5rem);
}

.page-header > span {
  color: var(--sc-muted);
}

.definition-note {
  font-size: 0.78rem;
}

.space-list,
.group-list {
  display: grid;
  gap: 1rem;
}

.space-section {
  display: grid;
  gap: 0.75rem;
}

.space-header {
  display: flex;
  align-items: end;
  justify-content: space-between;
  gap: 1rem;
  padding: 0 0.15rem;
}

.space-header h2 {
  margin: 0.15rem 0 0;
  font-size: 1.25rem;
}

.space-header p {
  margin: 0;
  color: var(--sc-muted);
  font-family: "IBM Plex Mono", monospace;
  font-size: 0.72rem;
}

@media (max-width: 700px) {
  .space-header {
    align-items: start;
    flex-direction: column;
    gap: 0.35rem;
  }
}
</style>
