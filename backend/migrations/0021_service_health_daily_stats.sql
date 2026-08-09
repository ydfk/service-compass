CREATE TABLE monitor_daily_health_stats (
  monitor_id TEXT NOT NULL,
  stat_date TEXT NOT NULL,
  check_count INTEGER NOT NULL DEFAULT 0,
  up_count INTEGER NOT NULL DEFAULT 0,
  down_count INTEGER NOT NULL DEFAULT 0,
  warning_count INTEGER NOT NULL DEFAULT 0,
  unknown_count INTEGER NOT NULL DEFAULT 0,
  incident_count INTEGER NOT NULL DEFAULT 0,
  estimated_downtime_seconds INTEGER NOT NULL DEFAULT 0,
  latency_sum_ms INTEGER NOT NULL DEFAULT 0,
  latency_count INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (monitor_id, stat_date),
  FOREIGN KEY(monitor_id) REFERENCES monitors(id) ON DELETE CASCADE
);

CREATE INDEX idx_monitor_daily_health_stats_date
ON monitor_daily_health_stats(stat_date, monitor_id);

INSERT INTO monitor_daily_health_stats (
  monitor_id,
  stat_date,
  check_count,
  up_count,
  down_count,
  warning_count,
  unknown_count,
  incident_count,
  estimated_downtime_seconds,
  latency_sum_ms,
  latency_count,
  updated_at
)
WITH ordered_checks AS (
  SELECT
    c.monitor_id,
    substr(c.checked_at, 1, 10) AS stat_date,
    c.status,
    c.latency_ms,
    c.checked_at,
    m.interval_sec,
    LAG(c.status) OVER (
      PARTITION BY c.monitor_id
      ORDER BY c.checked_at, c.id
    ) AS previous_status
  FROM monitor_checks c
  JOIN monitors m ON m.id = c.monitor_id
)
SELECT
  monitor_id,
  stat_date,
  COUNT(*),
  SUM(CASE WHEN status = 'up' THEN 1 ELSE 0 END),
  SUM(CASE WHEN status = 'down' THEN 1 ELSE 0 END),
  SUM(CASE WHEN status = 'warning' THEN 1 ELSE 0 END),
  SUM(CASE WHEN status NOT IN ('up', 'down', 'warning') THEN 1 ELSE 0 END),
  SUM(CASE WHEN status = 'down' AND (previous_status IS NULL OR previous_status <> 'down') THEN 1 ELSE 0 END),
  SUM(CASE WHEN status = 'down' THEN MAX(interval_sec, 5) ELSE 0 END),
  SUM(COALESCE(latency_ms, 0)),
  SUM(CASE WHEN latency_ms IS NOT NULL THEN 1 ELSE 0 END),
  MAX(checked_at)
FROM ordered_checks
GROUP BY monitor_id, stat_date;
