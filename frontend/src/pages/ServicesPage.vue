<script setup lang="ts">
import { Copy, Edit, Plus, Trash } from '@vicons/tabler'
import { useMediaQuery } from '@vueuse/core'
import {
  NButton,
  NCard,
  NCheckbox,
  NDataTable,
  NForm,
  NFormItem,
  NIcon,
  NInput,
  NInputNumber,
  NModal,
  NSelect,
  NSpace,
  NTag,
  useDialog,
  useMessage,
  type DataTableColumns,
  type PaginationProps,
} from 'naive-ui'
import { computed, h, onMounted, reactive, ref } from 'vue'
import { useRoute } from 'vue-router'
import { groupsApi, type GroupInput, type SpaceInput } from '../api/groups'
import { monitorsApi } from '../api/monitors'
import { servicesApi } from '../api/services'
import ServiceBatchEditorModal from '../components/ServiceBatchEditorModal.vue'
import ServiceEditorModal from '../components/ServiceEditorModal.vue'
import ServiceMobileList from '../components/ServiceMobileList.vue'
import StatusBadge from '../components/StatusBadge.vue'
import type { Group, Monitor, MonitorInput, Service, ServiceInput, Space, Status } from '../types'
import {
  cleanServiceInput,
  emptyHttpMonitor,
  emptyService,
  findServiceAddressWarnings,
  monitorToInput,
  serviceCertMonitor,
  serviceDockerMonitor,
  serviceHttpMonitor,
  serviceToInput,
  validateServiceDraft,
} from '../utils/serviceForms'
import { resolveServiceNotificationState, resolveServiceStatus } from '../utils/serviceStatus'
const spaces = ref<Space[]>([])
const groups = ref<Group[]>([])
const services = ref<Service[]>([])
const monitors = ref<Monitor[]>([])
const loading = ref(false)
const groupModal = ref(false)
const spaceModal = ref(false)
const serviceModal = ref(false)
const batchModal = ref(false)
const editingSpace = ref<Space | null>(null)
const editingGroup = ref<Group | null>(null)
const editingService = ref<Service | null>(null)
const serviceEditorTitle = ref('添加服务')
const draggingGroupId = ref<string | null>(null)
const search = ref('')
const selectedSpaceId = ref('')
const selectedGroupId = ref('')
const selectedStatus = ref<Status | ''>('')
const selectedServiceIds = ref<string[]>([])
const groupForm = ref<GroupInput>({ name: '', description: '', sort_order: 0 })
const spaceForm = ref<SpaceInput>({ name: '', description: '', sort_order: 0 })
const serviceForm = ref<ServiceInput>(emptyService())
const httpMonitor = ref<MonitorInput>(emptyHttpMonitor())
const message = useMessage()
const dialog = useDialog()
const route = useRoute()
const mobile = useMediaQuery('(max-width: 760px)')
const tablePagination = reactive<PaginationProps>({
  pageSize: 20,
  pageSizes: [20, 50, 100],
  showSizePicker: true,
})
const filteredServices = computed(() => {
  const keyword = search.value.trim().toLowerCase()
  return services.value.filter((service) => {
    if (selectedGroupId.value && service.group_id !== selectedGroupId.value) return false
    if (selectedSpaceId.value && serviceSpaceId(service) !== selectedSpaceId.value) return false
    if (selectedStatus.value && serviceStatus(service) !== selectedStatus.value) return false
    if (!keyword) return true
    const groupName = groupScope(service.group_id)
    return searchableText(
      service.name,
      service.description,
      groupName,
      service.public_url,
      service.local_url,
      service.docker_name,
      service.docker_image,
      service.docker_compose_project,
      service.docker_compose_service,
    ).includes(keyword)
  })
})
const scopedGroups = computed(() =>
  selectedSpaceId.value
    ? groups.value.filter((group) => group.space_id === selectedSpaceId.value)
    : groups.value,
)
const filterSpaceOptions = computed(() => [
  { label: '全部空间', value: '' },
  ...spaces.value.map((item) => ({ label: item.name, value: item.id })),
])
const spaceOptions = computed(() =>
  spaces.value.map((item) => ({ label: item.name, value: item.id })),
)
const groupOptions = computed(() => [
  { label: '全部分组', value: '' },
  ...scopedGroups.value.map((item) => ({
    label: `${spaceName(item.space_id)} / ${item.name}`,
    value: item.id,
  })),
])
const allFilteredSelected = computed(
  () =>
    filteredServices.value.length > 0 &&
    filteredServices.value.every((service) => selectedServiceIds.value.includes(service.id)),
)
const someFilteredSelected = computed(
  () =>
    !allFilteredSelected.value &&
    filteredServices.value.some((service) => selectedServiceIds.value.includes(service.id)),
)
const statusOptions = [
  { label: '全部状态', value: '' },
  { label: '在线', value: 'up' },
  { label: '异常', value: 'down' },
  { label: '告警', value: 'warning' },
  { label: '未知', value: 'unknown' },
]
const serviceAddressWarnings = computed(() =>
  findServiceAddressWarnings(serviceForm.value, services.value, editingService.value?.id),
)

const columns: DataTableColumns<Service> = [
  { type: 'selection' },
  {
    title: '状态',
    key: 'status',
    render: (row) => h(StatusBadge, { status: serviceStatus(row) }),
  },
  { title: '服务', key: 'name', render: (row) => h('strong', row.name) },
  {
    title: '空间 / 分组',
    key: 'group_id',
    render: (row) => groupScope(row.group_id),
  },
  {
    title: '外网地址',
    key: 'public_url',
    ellipsis: { tooltip: true },
    render: (row) => row.public_url || '—',
  },
  {
    title: '内网地址',
    key: 'local_url',
    ellipsis: { tooltip: true },
    render: (row) => row.local_url || '—',
  },
  {
    title: '监控',
    key: 'monitor',
    render: (row) =>
      monitors.value.some((item) => item.service_id === row.id && item.enabled)
        ? '已启用'
        : '未启用',
  },
  {
    title: '通知',
    key: 'notification',
    render: (row) => notificationTag(row),
  },
  {
    title: '操作',
    key: 'actions',
    render: (row) =>
      h(NSpace, null, {
        default: () => [
          action(Edit, '编辑', 'info', () => openService(row)),
          action(Copy, '克隆', 'warning', () => cloneService(row)),
          action(Trash, '删除', 'error', () => removeService(row)),
        ],
      }),
  },
]

function action(
  icon: typeof Edit,
  label: string,
  type: 'info' | 'warning' | 'error',
  onClick: () => void,
) {
  return h(
    NButton,
    { size: 'small', secondary: true, type, onClick },
    { icon: () => h(NIcon, { component: icon }), default: () => label },
  )
}

function searchableText(...values: Array<string | null | undefined>) {
  return values.filter(Boolean).join(' ').toLowerCase()
}

function spaceName(id?: string | null) {
  return spaces.value.find((item) => item.id === id)?.name ?? '默认空间'
}

function groupScope(groupId: string) {
  const group = groups.value.find((item) => item.id === groupId)
  if (!group) return '默认空间 / 未分组'
  return `${spaceName(group.space_id)} / ${group.name}`
}

function serviceStatus(service: Service): Status {
  return resolveServiceStatus(monitors.value, service.id)
}

function serviceNotificationState(service: Service) {
  return resolveServiceNotificationState(monitors.value, service.id)
}

function notificationTag(service: Service) {
  const state = serviceNotificationState(service)
  const label = state === 'enabled' ? '已开启' : state === 'disabled' ? '未开启' : '无监控'
  return h(
    NTag,
    { size: 'small', type: state === 'enabled' ? 'success' : 'default', bordered: false },
    { default: () => label },
  )
}

function serviceSpaceId(service: Service) {
  return (
    groups.value.find((group) => group.id === service.group_id)?.space_id || spaces.value[0]?.id
  )
}

function groupsInSpace(spaceId: string) {
  return groups.value.filter((group) => group.space_id === spaceId)
}

function serviceCount(groupId: string) {
  return services.value.filter((service) => service.group_id === groupId).length
}

function spaceServiceCount(spaceId: string) {
  return groupsInSpace(spaceId).reduce((count, group) => count + serviceCount(group.id), 0)
}

function selectSpace(spaceId: string) {
  selectedSpaceId.value = selectedSpaceId.value === spaceId ? '' : spaceId
  selectedGroupId.value = ''
}

function selectGroup(groupId: string, spaceId: string) {
  selectedSpaceId.value = spaceId
  selectedGroupId.value = selectedGroupId.value === groupId ? '' : groupId
}

function clearFilters() {
  selectedSpaceId.value = ''
  selectedGroupId.value = ''
  selectedStatus.value = ''
  search.value = ''
}

async function load() {
  loading.value = true
  try {
    ;[spaces.value, groups.value, services.value, monitors.value] = await Promise.all([
      groupsApi.spaces(),
      groupsApi.list(),
      servicesApi.list(),
      monitorsApi.list(),
    ])
  } finally {
    loading.value = false
  }
}

function toggleFilteredSelection(checked: boolean) {
  const filteredIds = filteredServices.value.map((service) => service.id)
  if (checked) {
    selectedServiceIds.value = [...new Set([...selectedServiceIds.value, ...filteredIds])]
    return
  }
  const filteredIdSet = new Set(filteredIds)
  selectedServiceIds.value = selectedServiceIds.value.filter((id) => !filteredIdSet.has(id))
}

function openBatchEditor() {
  if (selectedServiceIds.value.length === 0) return
  batchModal.value = true
}

async function handleBatchSaved(updated: number) {
  selectedServiceIds.value = []
  message.success(`已更新 ${updated} 个服务`)
  await load()
}

function openSpace(space?: Space) {
  editingSpace.value = space ?? null
  spaceForm.value = space
    ? {
        name: space.name,
        description: space.description,
        sort_order: space.sort_order,
      }
    : { name: '', description: '', sort_order: spaces.value.length }
  spaceModal.value = true
}

async function saveSpace() {
  if (!spaceForm.value.name.trim()) return message.warning('请输入空间名称')
  if (editingSpace.value) await groupsApi.updateSpace(editingSpace.value.id, spaceForm.value)
  else await groupsApi.createSpace(spaceForm.value)
  spaceModal.value = false
  message.success('空间已保存')
  await load()
}

function openGroup(group?: Group) {
  editingGroup.value = group ?? null
  groupForm.value = group
    ? {
        space_id: group.space_id,
        name: group.name,
        description: group.description,
        icon: group.icon,
        sort_order: group.sort_order,
      }
    : {
        space_id: spaces.value[0]?.id ?? null,
        name: '',
        description: '',
        sort_order: groups.value.length,
      }
  groupModal.value = true
}

async function saveGroup() {
  if (!groupForm.value.name.trim()) return message.warning('请输入分组名称')
  if (editingGroup.value) await groupsApi.update(editingGroup.value.id, groupForm.value)
  else await groupsApi.create(groupForm.value)
  groupModal.value = false
  message.success('分组已保存')
  await load()
}

function openService(service?: Service) {
  editingService.value = service ?? null
  serviceEditorTitle.value = service ? '编辑服务' : '添加服务'
  const monitor = service ? serviceHttpMonitor(monitors.value, service.id) : undefined
  const certMonitor = service ? serviceCertMonitor(monitors.value, service.id) : undefined
  const dockerMonitor = service ? serviceDockerMonitor(monitors.value, service.id) : undefined
  serviceForm.value = service
    ? serviceToInput(service, monitor, certMonitor, dockerMonitor)
    : emptyService()
  httpMonitor.value = monitor ? monitorToInput(monitor) : emptyHttpMonitor()
  serviceModal.value = true
}

function cloneService(service: Service) {
  editingService.value = null
  serviceEditorTitle.value = `克隆 ${service.name}`
  const monitor = serviceHttpMonitor(monitors.value, service.id)
  const certMonitor = serviceCertMonitor(monitors.value, service.id)
  const dockerMonitor = serviceDockerMonitor(monitors.value, service.id)
  serviceForm.value = serviceToInput(service, monitor, certMonitor, dockerMonitor)
  serviceForm.value.name = `${service.name} 副本`
  serviceForm.value.sort_order = service.sort_order + 1
  httpMonitor.value = monitor ? monitorToInput(monitor) : emptyHttpMonitor()
  serviceModal.value = true
}

async function saveService() {
  const validation = validateServiceDraft(serviceForm.value, httpMonitor.value)
  if (validation) return message.warning(validation)
  const duplicateWarning =
    serviceAddressWarnings.value.publicUrl || serviceAddressWarnings.value.localUrl
  if (duplicateWarning) return message.warning(duplicateWarning)
  const input = {
    ...cleanServiceInput(serviceForm.value),
    monitor: serviceForm.value.create_monitor ? { ...httpMonitor.value, enabled: true } : null,
  }
  try {
    if (editingService.value) await servicesApi.update(editingService.value.id, input)
    else await servicesApi.create(input)
  } catch (error) {
    return message.error(error instanceof Error ? error.message : '服务保存失败')
  }
  serviceModal.value = false
  message.success('服务、Docker 关联与监控设置已保存')
  await load()
}

function startGroupDrag(group: Group) {
  draggingGroupId.value = group.id
}

async function dropGroup(target: Group) {
  const sourceId = draggingGroupId.value
  draggingGroupId.value = null
  if (!sourceId || sourceId === target.id) return
  const ordered = [...groups.value]
  const sourceIndex = ordered.findIndex((group) => group.id === sourceId)
  const targetIndex = ordered.findIndex((group) => group.id === target.id)
  if (sourceIndex < 0 || targetIndex < 0) return
  const [source] = ordered.splice(sourceIndex, 1)
  ordered.splice(targetIndex, 0, source)
  groups.value = ordered
  await groupsApi.reorder(ordered.map((group, index) => ({ id: group.id, sort_order: index })))
  message.success('分组顺序已更新')
}

function addGroup(group: Group) {
  if (!groups.value.some((item) => item.id === group.id)) groups.value.push(group)
}

function removeService(service: Service) {
  dialog.warning({
    title: '删除服务',
    content: `确认删除 ${service.name}？`,
    positiveText: '删除',
    negativeText: '取消',
    maskClosable: false,
    onPositiveClick: async () => {
      await servicesApi.remove(service.id)
      await load()
    },
  })
}

onMounted(async () => {
  await load()
  const editId = typeof route.query.edit === 'string' ? route.query.edit : null
  if (editId) {
    const service = services.value.find((item) => item.id === editId)
    if (service) openService(service)
  }
})
</script>

<template>
  <header class="page-header"><div><p>SERVICE CATALOG</p><h1>服务</h1><span>服务是核心；Docker 关联和监控均可选。</span></div><NSpace class="header-actions"><NButton @click="openSpace()">新建空间</NButton><NButton @click="openGroup()">新建分组</NButton><NButton type="primary" @click="openService()"><template #icon><NIcon :component="Plus" /></template>添加服务</NButton></NSpace></header>
  <section v-if="spaces.length" class="relation-board">
    <NCard
      v-for="space in spaces"
      :key="space.id"
      size="small"
      class="space-card"
      :class="{ active: selectedSpaceId === space.id && !selectedGroupId }"
    >
      <div class="space-head" @click="selectSpace(space.id)">
        <div><strong>{{ space.name }}</strong><small>{{ groupsInSpace(space.id).length }} 分组 · {{ spaceServiceCount(space.id) }} 服务</small></div>
        <NButton quaternary circle size="small" @click.stop="openSpace(space)"><NIcon :component="Edit" /></NButton>
      </div>
      <div class="group-chain">
        <div
          v-for="group in groupsInSpace(space.id)"
          :key="group.id"
          class="group-pill"
          :class="{ active: selectedGroupId === group.id }"
          draggable="true"
          @dragstart="startGroupDrag(group)"
          @dragend="draggingGroupId = null"
          @dragover.prevent
          @drop.prevent="dropGroup(group)"
        >
          <button type="button" class="group-filter" @click="selectGroup(group.id, space.id)">
            <span>{{ group.name }}</span>
            <small>{{ serviceCount(group.id) }}</small>
          </button>
          <NButton quaternary circle size="small" class="group-edit" @click.stop="openGroup(group)"><NIcon :component="Edit" /></NButton>
        </div>
      </div>
    </NCard>
  </section>
  <NCard class="filter-card" size="small">
    <NSpace class="filter-bar">
      <NSelect v-model:value="selectedSpaceId" :options="filterSpaceOptions" class="filter-select" @update:value="selectedGroupId = ''" />
      <NSelect v-model:value="selectedGroupId" :options="groupOptions" class="filter-select" />
      <NSelect v-model:value="selectedStatus" :options="statusOptions" class="filter-select" />
      <NInput v-model:value="search" clearable placeholder="搜索服务、分组、地址、Docker 名称或镜像" class="filter-search" />
      <NButton secondary @click="clearFilters">清除筛选</NButton>
    </NSpace>
  </NCard>
  <NCard class="batch-toolbar" size="small">
    <div class="batch-selection">
      <NCheckbox
        :checked="allFilteredSelected"
        :indeterminate="someFilteredSelected"
        @update:checked="toggleFilteredSelection"
      >
        全选当前结果
      </NCheckbox>
      <span>已选 {{ selectedServiceIds.length }} 项</span>
    </div>
    <NSpace>
      <NButton v-if="selectedServiceIds.length" quaternary @click="selectedServiceIds = []">取消选择</NButton>
      <NButton type="primary" secondary :disabled="selectedServiceIds.length === 0" @click="openBatchEditor">
        批量修改
      </NButton>
    </NSpace>
  </NCard>
  <NDataTable
    v-if="!mobile"
    v-model:checked-row-keys="selectedServiceIds"
    :columns="columns"
    :data="filteredServices"
    :loading="loading"
    :row-key="(row: Service) => row.id"
    :pagination="tablePagination"
    :scroll-x="1180"
  />
  <ServiceMobileList
    v-else
    v-model:selected-ids="selectedServiceIds"
    :services="filteredServices"
    :monitors="monitors"
    :groups="groups"
    :spaces="spaces"
    :loading="loading"
    @edit="openService"
    @clone="cloneService"
    @remove="removeService"
  />
  <ServiceBatchEditorModal
    v-model:show="batchModal"
    :selected-ids="selectedServiceIds"
    :groups="groups"
    :spaces="spaces"
    @saved="handleBatchSaved"
  />
  <NModal
    v-model:show="spaceModal"
    preset="card"
    :title="editingSpace ? '编辑空间' : '新建空间'"
    class="group-modal"
    :mask-closable="false"
  >
    <NForm>
      <NFormItem label="名称"><NInput v-model:value="spaceForm.name" /></NFormItem>
      <NFormItem label="说明"><NInput v-model:value="spaceForm.description" type="textarea" /></NFormItem>
      <NFormItem label="排序"><NInputNumber v-model:value="spaceForm.sort_order" /></NFormItem>
      <NButton type="primary" block @click="saveSpace">保存空间</NButton>
    </NForm>
  </NModal>
  <NModal
    v-model:show="groupModal"
    preset="card"
    :title="editingGroup ? '编辑分组' : '新建分组'"
    class="group-modal"
    :mask-closable="false"
  >
    <NForm>
      <NFormItem label="空间"><NSelect v-model:value="groupForm.space_id" :options="spaceOptions" placeholder="选择所属空间" /></NFormItem>
      <NFormItem label="名称"><NInput v-model:value="groupForm.name" /></NFormItem>
      <NFormItem label="说明"><NInput v-model:value="groupForm.description" type="textarea" /></NFormItem>
      <NFormItem label="排序"><NInputNumber v-model:value="groupForm.sort_order" /></NFormItem>
      <NButton type="primary" block @click="saveGroup">保存分组</NButton>
    </NForm>
  </NModal>
  <ServiceEditorModal v-model:show="serviceModal" v-model:form="serviceForm" v-model:monitor="httpMonitor" :groups="groups" :spaces="spaces" :editing="Boolean(editingService)" :title="serviceEditorTitle" :public-url-warning="serviceAddressWarnings.publicUrl" :local-url-warning="serviceAddressWarnings.localUrl" @group-created="addGroup" @save="saveService" />
</template>

<style scoped>
.page-header { display: flex; align-items: end; justify-content: space-between; gap: 2rem; margin-bottom: 1.5rem; }
.page-header p { margin: 0; color: #5da9ff; font-family: "IBM Plex Mono", monospace; font-size: 0.68rem; letter-spacing: 0.2em; }
.page-header h1 { margin: 0.3rem 0; font-size: 2.1rem; }
.page-header span { color: #75859b; }
.relation-board { display: grid; grid-template-columns: repeat(auto-fill, minmax(18rem, 1fr)); gap: 0.75rem; margin-bottom: 1rem; }
.space-card { border-color: rgb(148 163 184 / 16%); background: color-mix(in srgb, var(--sc-card) 92%, transparent); transition: border-color 160ms ease, background 160ms ease; }
.space-card.active { border-color: rgb(96 165 250 / 42%); background: rgb(96 165 250 / 8%); }
.space-head { display: flex; align-items: center; justify-content: space-between; gap: 0.8rem; cursor: pointer; }
.space-head > div { display: grid; gap: 0.15rem; min-width: 0; }
.space-head strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.space-head small, .group-chain small { color: var(--sc-muted); }
.group-chain { display: flex; flex-wrap: wrap; gap: 0.4rem; margin-top: 0.7rem; }
.group-pill { display: inline-flex; align-items: center; gap: 0.15rem; max-width: 100%; padding: 0.12rem 0.16rem 0.12rem 0.52rem; border: 1px solid rgb(148 163 184 / 14%); border-radius: 999px; background: rgb(148 163 184 / 7%); color: var(--sc-text); cursor: grab; font-size: 0.75rem; }
.group-pill.active { border-color: rgb(52 211 153 / 28%); background: rgb(52 211 153 / 12%); color: var(--sc-success); }
.group-filter { display: inline-flex; align-items: center; gap: 0.35rem; min-width: 0; padding: 0; border: 0; background: transparent; color: inherit; cursor: pointer; font: inherit; }
.group-filter > span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.group-edit { flex: 0 0 auto; }
.filter-card { margin-bottom: 0.8rem; }
.filter-bar { width: 100%; }
.filter-select { width: 12rem; }
.filter-search { width: min(42rem, 100%); flex: 1 1 24rem; }
.batch-toolbar { margin-bottom: 0.8rem; }
.batch-toolbar :deep(.n-card__content) { display: flex; align-items: center; justify-content: space-between; gap: 1rem; }
.batch-selection { display: flex; align-items: center; gap: 0.9rem; }
.batch-selection > span { color: var(--sc-muted); }
.group-modal { width: min(28rem, calc(100vw - 1.5rem)); }
@media (max-width: 760px) {
  .page-header { align-items: flex-start; flex-direction: column; gap: 1rem; }
  .header-actions { width: 100%; }
  .filter-select, .filter-search { width: 100%; }
  .relation-board { grid-template-columns: 1fr; }
  .batch-toolbar :deep(.n-card__content) { align-items: stretch; flex-direction: column; }
  .batch-selection { justify-content: space-between; }
}
</style>
