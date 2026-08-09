<script setup lang="ts">
import { NButton, NButtonGroup, NSelect } from 'naive-ui'
import { computed } from 'vue'
import type { HealthRange } from '../../api/healthStatistics'
import type { Group, Space } from '../../types'

const props = defineProps<{
  spaces: Space[]
  groups: Group[]
  loading: boolean
}>()
const emit = defineEmits<{ refresh: [] }>()
const range = defineModel<HealthRange>('range', { required: true })
const spaceId = defineModel<string>('spaceId', { required: true })
const groupId = defineModel<string>('groupId', { required: true })

const spaceOptions = computed(() => [
  { label: '全部空间', value: '' },
  ...props.spaces.map((space) => ({ label: space.name, value: space.id })),
])
const groupOptions = computed(() => [
  { label: '全部分组', value: '' },
  ...props.groups.map((group) => ({ label: group.name, value: group.id })),
])
const rangeOptions: Array<{ label: string; value: HealthRange }> = [
  { label: '7 天', value: '7d' },
  { label: '15 天', value: '15d' },
  { label: '30 天', value: '30d' },
  { label: '365 天', value: '365d' },
]
</script>

<template>
  <section class="filters" aria-label="健康统计筛选">
    <div class="selectors">
      <NSelect v-model:value="spaceId" :options="spaceOptions" aria-label="选择空间" />
      <NSelect v-model:value="groupId" :options="groupOptions" aria-label="选择分组" />
    </div>
    <div class="range-actions">
      <NButtonGroup>
        <NButton
          v-for="option in rangeOptions"
          :key="option.value"
          size="small"
          :type="range === option.value ? 'primary' : 'default'"
          :secondary="range !== option.value"
          @click="range = option.value"
        >
          {{ option.label }}
        </NButton>
      </NButtonGroup>
      <NButton size="small" secondary :loading="loading" @click="emit('refresh')">刷新</NButton>
    </div>
  </section>
</template>

<style scoped>
.filters {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 1rem;
  padding: 0.85rem;
  border: 1px solid var(--sc-border);
  border-radius: 0.9rem;
  background: var(--sc-card);
}

.selectors,
.range-actions {
  display: flex;
  align-items: center;
  gap: 0.65rem;
}

.selectors :deep(.n-select) {
  width: 12rem;
}

@media (max-width: 760px) {
  .filters,
  .selectors,
  .range-actions {
    align-items: stretch;
  }

  .filters {
    flex-direction: column;
  }

  .selectors {
    display: grid;
    grid-template-columns: 1fr 1fr;
  }

  .selectors :deep(.n-select) {
    width: 100%;
  }

  .range-actions {
    justify-content: space-between;
    overflow-x: auto;
  }
}
</style>
