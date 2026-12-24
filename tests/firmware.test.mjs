import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const read = file => readFileSync(path.join(root, file), "utf8");

test("S3 simulator sends the dashboard metrics and keeps pump safety data internal", () => {
  const source = read("firmware/esp32s3-sensor-simulator/src/main.cpp");
  for (const key of ["ph", "tds", "temp", "humidity", "water_temp"]) {
    assert.match(source, new RegExp(`sample\\["${key}"\\]`), `missing simulated metric: ${key}`);
  }
  assert.match(source, /sample\["water_level_pct"\] = 75/);
  assert.match(source, /Serial1\.begin\(115200, SERIAL_8N1, UART_RX_PIN, UART_TX_PIN\)/);
  assert.match(source, /constexpr int UART_RX_PIN = 16/);
  assert.match(source, /constexpr int UART_TX_PIN = 17/);
  assert.match(source, /constexpr int RELAY_PUMP_PIN = 6/);
  assert.match(source, /constexpr int RELAY_SECOND_PIN = 7/);
  assert.match(source, /#if defined\(PSC_CLASSIC_ESP32\) \|\| defined\(CONFIG_IDF_TARGET_ESP32\)/);
  assert.match(source, /constexpr int UART_RX_PIN = 32/);
  assert.match(source, /constexpr int UART_TX_PIN = 33/);
  assert.match(source, /constexpr int RELAY_PUMP_PIN = 25/);
  assert.match(source, /constexpr int RELAY_SECOND_PIN = 26/);
  assert.match(source, /Serial\.printf\("UART1: RX GPIO%d, TX GPIO%d/);
  assert.match(read("firmware/esp32s3-sensor-simulator/platformio.ini"), /\[env:esp32dev\][\s\S]*?board = esp32dev/);
});

test("C6 gateway posts the existing Cloudflare contract and provides captive Wi-Fi setup", () => {
  const source = read("firmware/esp32c6-cloudflare-gateway/src/main.cpp");
  const secretsExample = read("firmware/esp32c6-cloudflare-gateway/include/secrets.h.example");
  for (const key of ["device_id", "type", "temp", "humidity", "water_temp", "ph", "tds", "relay1_actual", "relay2_actual"]) {
    assert.match(source, new RegExp(`(?:payload|data)\\["${key}"\\]`), `missing API field: ${key}`);
  }
  assert.match(source, /http\.addHeader\("X-Device-Token", DEVICE_TOKEN\)/);
  assert.match(source, /http\.POST\(requestBody\)/);
  assert.match(source, /\[Wi-Fi\] Connected to %s/);
  assert.match(source, /\[Wi-Fi\] IP: %s, RSSI: %d dBm/);
  assert.match(source, /\[UART\] Sensor sample received/);
  assert.match(source, /#if defined\(PSC_CLASSIC_ESP32\) \|\| defined\(CONFIG_IDF_TARGET_ESP32\)/);
  assert.match(source, /UART1: RX GPIO%d, TX GPIO%d/);
  assert.match(read("firmware/esp32c6-cloudflare-gateway/platformio.ini"), /\[env:esp32dev\][\s\S]*?board = esp32dev/);
  assert.match(source, /portalServer\.on\("\/save", HTTP_POST/);
  assert.match(source, /portalServer\.on\("\/status", HTTP_GET/);
  assert.match(source, /dnsServer\.start\(DNS_PORT, "\*", PORTAL_IP\)/);
  assert.match(secretsExample, /replace-with-cloudflare-device-token/);
});
