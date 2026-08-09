import { computed, onMounted, onUnmounted, shallowRef, watch } from 'vue'
import {
  healthStatisticsApi,
  type HealthRange,
  type HealthStatisticsPayload,
} from '../api/healthStatistics'
import { groupsApi } from '../api/groups'
import type { Group, Space } from '../types'
import { UNGROUPED_ID } from '../utils/serviceForms'

const DEFAULT_SPACE_ID = '00000000-0000-0000-0000-000000000001'

export function useHealthStatistics() {
  const range = shallowRef<HealthRange>('7d')
  const spaceId = shallowRef('')
  const groupId = shallowRef('')
  const spaces = shallowRef<Space[]>([])
  const groups = shallowRef<Group[]>([])
  const payload = shallowRef<HealthStatisticsPayload | null>(null)
  const loading = shallowRef(false)
  const error = shallowRef('')
  const initialized = shallowRef(false)
  let requestController: AbortController | null = null

  const availableGroups = computed(() =>
    spaceId.value ? groups.value.filter((group) => group.space_id === spaceId.value) : groups.value,
  )

  watch(spaceId, () => {
    if (groupId.value && !availableGroups.value.some((group) => group.id === groupId.value)) {
      groupId.value = ''
    }
  })

  watch([range, spaceId, groupId], () => {
    if (initialized.value) void refresh()
  })

  onMounted(async () => {
    loading.value = true
    try {
      const [spaceRows, groupRows] = await Promise.all([groupsApi.spaces(), groupsApi.list()])
      spaces.value = spaceRows
      groups.value = [ungroupedFilter(), ...groupRows]
      initialized.value = true
      await refresh()
    } catch (cause) {
      error.value = errorMessage(cause)
    } finally {
      loading.value = false
    }
  })

  onUnmounted(() => requestController?.abort())

  async function refresh() {
    requestController?.abort()
    const controller = new AbortController()
    requestController = controller
    loading.value = true
    error.value = ''
    try {
      payload.value = await healthStatisticsApi.get({
        range: range.value,
        space_id: spaceId.value || undefined,
        group_id: groupId.value || undefined,
        signal: controller.signal,
      })
    } catch (cause) {
      if (cause instanceof DOMException && cause.name === 'AbortError') return
      error.value = errorMessage(cause)
    } finally {
      if (requestController === controller) {
        requestController = null
        loading.value = false
      }
    }
  }

  return {
    range,
    spaceId,
    groupId,
    spaces,
    availableGroups,
    payload,
    loading,
    error,
    refresh,
  }
}

function ungroupedFilter(): Group {
  return {
    id: UNGROUPED_ID,
    space_id: DEFAULT_SPACE_ID,
    name: '未分组',
    description: null,
    icon: null,
    sort_order: -1,
    created_at: '',
    updated_at: '',
  }
}

function errorMessage(cause: unknown) {
  return cause instanceof Error ? cause.message : '健康统计加载失败'
}
