<script setup lang="ts">
import { NButton, NForm, NFormItem, NModal, NSelect, useMessage } from 'naive-ui'
import { computed, ref, watch } from 'vue'
import { notificationsApi } from '../api/notifications'
import { servicesApi } from '../api/services'
import type { Group, NotificationChannel, ServiceBatchInput, Space } from '../types'

const props = defineProps<{
  selectedIds: string[]
  groups: Group[]
  spaces: Space[]
}>()
const show = defineModel<boolean>('show', { required: true })
const emit = defineEmits<{ saved: [updated: number] }>()
const message = useMessage()
const saving = ref(false)
const channels = ref<NotificationChannel[]>([])
const groupId = ref<string | null>(null)
const enabled = ref<'keep' | 'show' | 'hide'>('keep')
const notification = ref<'keep' | 'on' | 'off'>('keep')
const channelIds = ref<string[]>([])
const ungroupedGroupId = '00000000-0000-0000-0000-000000000000'

const groupOptions = computed(() => [
  { label: '默认空间 / 未分组', value: ungroupedGroupId },
  ...props.groups.map((group) => ({
    label: `${spaceName(group.space_id)} / ${group.name}`,
    value: group.id,
  })),
])
const channelOptions = computed(() =>
  channels.value
    .filter((channel) => channel.enabled)
    .map((channel) => ({ label: channel.name, value: channel.id })),
)

watch(show, async (visible) => {
  if (!visible) return
  groupId.value = null
  enabled.value = 'keep'
  notification.value = 'keep'
  channelIds.value = []
  try {
    channels.value = await notificationsApi.channels()
  } catch {
    channels.value = []
    message.error('通知通道加载失败，仍可修改分组和展示状态')
  }
})

function spaceName(spaceId?: string | null) {
  return props.spaces.find((space) => space.id === spaceId)?.name ?? '默认空间'
}

async function save() {
  const input: ServiceBatchInput = { ids: props.selectedIds }
  if (groupId.value) input.group_id = groupId.value
  if (enabled.value !== 'keep') input.enabled = enabled.value === 'show'
  if (notification.value !== 'keep') {
    input.status_notify_enabled = notification.value === 'on'
    input.status_notification_channel_ids = notification.value === 'on' ? channelIds.value : []
  }
  if (Object.keys(input).length === 1) return message.warning('请至少选择一项修改内容')
  if (input.status_notify_enabled && !input.status_notification_channel_ids?.length) {
    return message.warning('开启通知时必须选择通知通道')
  }

  saving.value = true
  try {
    const result = await servicesApi.batchUpdate(input)
    show.value = false
    emit('saved', result.updated)
  } catch (error) {
    message.error(error instanceof Error ? error.message : '批量修改失败')
  } finally {
    saving.value = false
  }
}
</script>

<template>
  <NModal
    v-model:show="show"
    preset="card"
    :title="`批量修改 ${selectedIds.length} 个服务`"
    class="group-modal"
    :mask-closable="false"
  >
    <NForm label-placement="top">
      <NFormItem label="移动到分组">
        <NSelect v-model:value="groupId" :options="groupOptions" clearable placeholder="不修改所属分组" />
      </NFormItem>
      <NFormItem label="前台展示">
        <NSelect
          v-model:value="enabled"
          :options="[
            { label: '不修改', value: 'keep' },
            { label: '显示服务', value: 'show' },
            { label: '隐藏服务', value: 'hide' },
          ]"
        />
      </NFormItem>
      <NFormItem label="状态通知">
        <NSelect
          v-model:value="notification"
          :options="[
            { label: '不修改', value: 'keep' },
            { label: '开启通知', value: 'on' },
            { label: '关闭通知', value: 'off' },
          ]"
        />
      </NFormItem>
      <NFormItem v-if="notification === 'on'" label="通知通道">
        <NSelect
          v-model:value="channelIds"
          :options="channelOptions"
          multiple
          filterable
          placeholder="选择一个或多个已启用通道"
        />
      </NFormItem>
      <p class="batch-note">留在“不修改”的项目会保持每个服务原有设置。</p>
      <NButton type="primary" block :loading="saving" @click="save">应用批量修改</NButton>
    </NForm>
  </NModal>
</template>

<style scoped>
.group-modal { width: min(28rem, calc(100vw - 1.5rem)); }
.batch-note { margin: 0 0 1rem; color: var(--sc-muted); font-size: 0.78rem; }
</style>
