-- PSC Farm D1 schema. Safe to apply to compatible existing tables.
-- No seed users, admin promotion, or destructive statements.

CREATE TABLE IF NOT EXISTS users (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  email TEXT NOT NULL COLLATE NOCASE UNIQUE,
  name TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL DEFAULT 'user',
  status TEXT NOT NULL DEFAULT 'pending',
  picture TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS sensors (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  temp REAL NOT NULL DEFAULT 0,
  humidity REAL NOT NULL DEFAULT 0,
  water_temp REAL NOT NULL DEFAULT 0,
  light REAL NOT NULL DEFAULT 0,
  ph REAL NOT NULL DEFAULT 0,
  tds REAL NOT NULL DEFAULT 0,
  relay1_actual INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  category TEXT NOT NULL,
  action TEXT NOT NULL,
  time TEXT NOT NULL,
  timestamp TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_nocase
  ON users(email COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS idx_sensors_created_at_desc
  ON sensors(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_logs_timestamp_desc
  ON logs(timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_logs_category_id
  ON logs(category, id DESC);
