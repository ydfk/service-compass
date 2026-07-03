CREATE INDEX IF NOT EXISTS idx_monitor_checks_monitor_time_id
ON monitor_checks(monitor_id, checked_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS idx_monitors_service_enabled_type
ON monitors(service_id, enabled, monitor_type);
