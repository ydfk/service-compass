<script setup lang="ts">
import { Bell, Copy, Edit, Trash } from '@vicons/tabler'
import { NButton, NCard, NCheckbox, NIcon, NSpace, NTag } from 'naive-ui'
import type { Group, Monitor, Service, Space } from '../types'
import { resolveServiceNotificationState, resolveServiceStatus } from '../utils/serviceStatus'
import StatusBadge from './StatusBadge.vue'

const props = defineProps<{
  services: Service[]
  monitors: Monitor[]
  groups: Group[]
  spaces: Space[]
  loading: boolean
}>()
const selectedIds = defineModel<string[]>('selectedIds', { required: true })
const emit = defineEmits<{
  edit: [service: Service]
  clone: [service: Service]
  remove: [service: Service]
}>()

function toggleSelection(serviceId: string, checked: boolean) {
  if (checked) {
    if (!selectedIds.value.includes(serviceId))
      selectedIds.value = [...selectedIds.value, serviceId]
    return
  }
  selectedIds.value = selectedIds.value.filter((id) => id !== serviceId)
}

function groupScope(groupId: string) {
  const group = props.groups.find((item) => item.id === groupId)
  if (!group) return '默认空间 / 未分组'
  const spaceName = props.spaces.find((item) => item.id === group.space_id)?.name ?? '默认空间'
  return `${spaceName} / ${group.name}`
}
</script>

<template>
  <div class="mobile-service-list" :class="{ loading }">
    <NCard v-for="service in services" :key="service.id" size="small" class="mobile-service-card">
      <div class="mobile-service-head">
        <NCheckbox
          :checked="selectedIds.includes(service.id)"
          @update:checked="toggleSelection(service.id, $event)"
        >
          <strong>{{ service.name }}</strong>
        </NCheckbox>
        <StatusBadge :status="resolveServiceStatus(monitors, service.id)" />
      </div>
      <p class="mobile-service-scope">{{ groupScope(service.group_id) }}</p>
      <div class="mobile-service-flags">
        <NTag size="small" :type="resolveServiceNotificationState(monitors, service.id) === 'enabled' ? 'success' : 'default'" :bordered="false">
          <template #icon><NIcon :component="Bell" /></template>
          {{ resolveServiceNotificationState(monitors, service.id) === 'enabled' ? '通知已开启' : resolveServiceNotificationState(monitors, service.id) === 'disabled' ? '通知未开启' : '无监控' }}
        </NTag>
        <NTag size="small" :type="service.enabled ? 'info' : 'default'" :bordered="false">
          {{ service.enabled ? '服务已显示' : '服务已隐藏' }}
        </NTag>
      </div>
      <div v-if="service.public_url || service.local_url" class="mobile-service-urls">
        <span v-if="service.public_url">外网 · {{ service.public_url }}</span>
        <span v-if="service.local_url">内网 · {{ service.local_url }}</span>
      </div>
      <NSpace class="mobile-service-actions">
        <NButton size="small" secondary type="info" @click="emit('edit', service)"><template #icon><NIcon :component="Edit" /></template>编辑</NButton>
        <NButton size="small" secondary type="warning" @click="emit('clone', service)"><template #icon><NIcon :component="Copy" /></template>克隆</NButton>
        <NButton size="small" secondary type="error" @click="emit('remove', service)"><template #icon><NIcon :component="Trash" /></template>删除</NButton>
      </NSpace>
    </NCard>
    <NCard v-if="!loading && services.length === 0" size="small" class="mobile-empty">
      没有符合条件的服务
    </NCard>
  </div>
</template>

<style scoped>
.mobile-service-list { display: grid; gap: 0.7rem; opacity: 1; transition: opacity 160ms ease; }
.mobile-service-list.loading { opacity: 0.55; }
.mobile-service-card { border-color: rgb(148 163 184 / 15%); }
.mobile-service-head { display: flex; align-items: center; justify-content: space-between; gap: 0.7rem; }
.mobile-service-head :deep(.n-checkbox__label) { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mobile-service-scope { margin: 0.55rem 0; color: var(--sc-muted); font-size: 0.78rem; }
.mobile-service-flags { display: flex; flex-wrap: wrap; gap: 0.4rem; }
.mobile-service-urls { display: grid; gap: 0.2rem; margin-top: 0.65rem; color: var(--sc-subtle); font-family: "IBM Plex Mono", monospace; font-size: 0.7rem; }
.mobile-service-urls span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mobile-service-actions { width: 100%; margin-top: 0.8rem; }
.mobile-empty { color: var(--sc-muted); text-align: center; }
</style>
