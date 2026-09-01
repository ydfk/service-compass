ALTER TABLE notification_open_events ADD COLUMN aggregate_id TEXT;

CREATE INDEX idx_notification_open_aggregate
ON notification_open_events(channel_id, aggregate_id);
