CREATE TABLE notification_pending_events (
  monitor_id TEXT NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  channel_id TEXT NOT NULL REFERENCES notification_channels(id) ON DELETE CASCADE,
  event_type TEXT NOT NULL CHECK(event_type IN ('monitor_down', 'monitor_recovery')),
  due_at TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY(monitor_id, channel_id, event_type)
);

CREATE INDEX idx_notification_pending_due
ON notification_pending_events(due_at, channel_id, event_type);

CREATE TABLE notification_open_events (
  monitor_id TEXT NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  channel_id TEXT NOT NULL REFERENCES notification_channels(id) ON DELETE CASCADE,
  event_type TEXT NOT NULL CHECK(event_type IN ('monitor_down', 'monitor_warning')),
  opened_at TEXT NOT NULL,
  PRIMARY KEY(monitor_id, channel_id)
);

INSERT OR IGNORE INTO settings (key, value, updated_at)
VALUES
  ('notification_http_aggregation_window_sec', '120', datetime('now')),
  ('notification_http_aggregation_threshold', '2', datetime('now'));
