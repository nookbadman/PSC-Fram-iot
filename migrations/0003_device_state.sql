-- Strongly-consistent desired actuator state for instant relay control without KV eventual-consistency lag.
CREATE TABLE IF NOT EXISTS device_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  relay1_desired INTEGER NOT NULL DEFAULT 0,
  relay2_desired INTEGER NOT NULL DEFAULT 0,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
