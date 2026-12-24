-- Optional telemetry values remain NULL until a device reports calibrated data.
ALTER TABLE sensors ADD COLUMN light_adc REAL;
ALTER TABLE sensors ADD COLUMN light_lux REAL;
ALTER TABLE sensors ADD COLUMN water_flow_lpm REAL;
ALTER TABLE sensors ADD COLUMN water_level_pct REAL;
ALTER TABLE sensors ADD COLUMN relay2_actual INTEGER;

CREATE TABLE IF NOT EXISTS farm_settings (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  settings_json TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

INSERT OR IGNORE INTO farm_settings (id, settings_json) VALUES (
  1,
  '{"targets":{"ph":{"min":5.5,"max":6.5},"tds":{"min":560,"max":840},"water_flow_lpm":{"min":3,"max":6},"light_lux":{"min":12000,"max":25000},"water_level_min_pct":30}}'
);
