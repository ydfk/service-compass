# 服务健康统计实施计划

## 目标

- 新增类似 Uptime Kuma 的健康统计页面，支持 7、15、30、365 天。
- 按空间、分组分层展示，并允许筛选空间和分组。
- 展示当前在线状态、健康率、故障率、故障次数、估算故障时长、平均延迟和每日趋势。
- 365 天数据不依赖会被清理的原始 `monitor_checks`，同时保留现有监控状态、通知和原始历史行为。

## 统计口径

- 统计对象：已启用服务下的已启用监控，证书监控不计入服务在线率，与现有仪表盘口径保持一致。
- 健康率：`up` 检查数 / 全部有效检查数。
- 故障率：`down` 检查数 / 全部有效检查数；`warning` 和 `unknown` 分开统计。
- 故障次数：单个监控从非 `down` 进入 `down` 的次数。
- 估算故障时长：`down` 检查按该监控检查周期累计；页面明确标注为估算值。
- 服务存在多个监控时按所有检查样本汇总；当前状态继续采用 `down > warning > unknown > up` 的最严重状态。
- 没有检查数据时不伪造 100% 可用率，显示为“暂无数据”。

## 后端与数据

- [x] 新增迁移 `backend/migrations/0021_service_health_daily_stats.sql`：创建每监控每日汇总表、索引，并回填当前仍保留的原始检查。
- [x] 修改 `backend/src/monitor/status.rs`：保存原始检查、日汇总和当前状态时使用同一事务。
- [x] 新增日汇总写入模块，累计状态计数、故障转换、延迟与估算故障秒数。
- [x] 修改历史清理流程：日汇总保留 400 天，原始检查仍遵循现有天数和条数限制。
- [x] 新增 `GET /api/health-statistics`，支持 `range=7d|15d|30d|365d`、`space_id`、`group_id`，返回空间/分组/服务层级与每日趋势。
- [x] 为统计写入、区间校验、筛选和汇总口径增加 Rust/API 测试。

## 前端组件图

- [x] `HealthStatisticsPage.vue`：路由级组合页面，只连接筛选器、总览和分组列表。
- [x] `useHealthStatistics.ts`：持有筛选源状态、请求生命周期和刷新动作。
- [x] `HealthStatisticsFilters.vue`：空间、分组、时间范围控件；通过 typed `v-model` 输出选择。
- [x] `HealthSummaryCards.vue`：展示区间总览，不直接请求数据。
- [x] `HealthGroupSection.vue`：展示一个分组及其服务统计列表。
- [x] `HealthTimeline.vue`：展示每日可用率色条与无数据状态，支持 365 天横向密集视图。
- [x] 新增 API 类型与调用、管理路由和“健康统计”导航入口。

## 交互与展示

- [x] 默认范围为 7 天、默认展示全部空间；空间变化时自动清空不属于该空间的分组筛选。
- [x] 时间范围和筛选变化后自动刷新，显示加载和错误状态。
- [x] 桌面端以紧凑统计行展示，移动端改为可读卡片；每日趋势不引入图表依赖，使用轻量 CSS 色条。
- [x] 明示覆盖天数和估算口径，避免把缺失数据误认为在线。

## 验证

- [x] `cargo fmt --all -- --check`
- [x] `cargo test --workspace`
- [x] `cargo clippy --workspace --all-targets -- -D warnings`
- [x] 前端 `pnpm lint`
- [x] 前端 `pnpm build`
- [x] `git diff --check`
