ALTER TABLE admin_users ADD COLUMN passkey_user_id TEXT;

CREATE UNIQUE INDEX idx_admin_users_passkey_user_id
ON admin_users(passkey_user_id);

CREATE TABLE passkey_credentials (
  id TEXT PRIMARY KEY,
  admin_user_id INTEGER NOT NULL DEFAULT 1 REFERENCES admin_users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  credential_id TEXT NOT NULL UNIQUE,
  credential_json TEXT NOT NULL,
  created_at TEXT NOT NULL,
  last_used_at TEXT
);

CREATE INDEX idx_passkey_credentials_admin_user
ON passkey_credentials(admin_user_id, created_at);
