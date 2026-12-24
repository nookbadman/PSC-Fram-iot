-- PSC Farm D1 schema. Safe to re-run for compatible existing tables.
-- This file intentionally contains no seed users or admin promotion.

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
  light_adc REAL,
  light_lux REAL,
  ph REAL NOT NULL DEFAULT 0,
  tds REAL NOT NULL DEFAULT 0,
  water_flow_lpm REAL,
  water_level_pct REAL,
  relay1_actual INTEGER NOT NULL DEFAULT 0,
  relay2_actual INTEGER,
  created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS farm_settings (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  settings_json TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS device_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  relay1_desired INTEGER NOT NULL DEFAULT 0,
  relay2_desired INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

INSERT OR IGNORE INTO farm_settings (id, settings_json) VALUES (
  1,
  '{"targets":{"ph":{"min":5.5,"max":6.5},"tds":{"min":560,"max":840},"water_flow_lpm":{"min":3,"max":6},"light_lux":{"min":12000,"max":25000},"water_level_min_pct":30}}'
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
