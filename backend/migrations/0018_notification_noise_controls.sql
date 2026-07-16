INSERT OR IGNORE INTO settings (key, value, updated_at)
VALUES
  ('notification_failure_threshold', '2', datetime('now')),
  ('notification_group_burst_limit', '3', datetime('now')),
  ('notification_group_burst_window_sec', '120', datetime('now'));

CREATE INDEX idx_notification_delivery_channel_event_time
ON notification_deliveries(channel_id, event_type, success, delivered_at DESC);

UPDATE notification_deliveries
SET error_message = '通知发送失败（历史敏感参数已脱敏）'
WHERE lower(COALESCE(error_message, '')) LIKE '%token=%'
   OR lower(COALESCE(error_message, '')) LIKE '%api_key=%'
   OR lower(COALESCE(error_message, '')) LIKE '%password=%'
   OR lower(COALESCE(error_message, '')) LIKE '%secret=%';
