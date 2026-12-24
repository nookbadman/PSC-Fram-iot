#include <Arduino.h>
#include <ArduinoJson.h>

#include <math.h>

namespace {
#if defined(PSC_CLASSIC_ESP32) || defined(CONFIG_IDF_TARGET_ESP32)
constexpr int UART_RX_PIN = 32;
constexpr int UART_TX_PIN = 33;
constexpr int RELAY_PUMP_PIN = 25;
constexpr int RELAY_SECOND_PIN = 26;
#else
constexpr int UART_RX_PIN = 16;
constexpr int UART_TX_PIN = 17;
constexpr int RELAY_PUMP_PIN = 6;
constexpr int RELAY_SECOND_PIN = 7;
#endif
constexpr bool RELAY_ACTIVE_LOW = true;
constexpr uint32_t SAMPLE_INTERVAL_MS = 5000;
constexpr size_t UART_LINE_CAPACITY = 256;

char uartLine[UART_LINE_CAPACITY];
size_t uartLength = 0;
uint32_t lastSampleAt = 0;
bool pumpOn = false;
bool secondRelayOn = false;

void writeRelay(int pin, bool on) {
  const uint8_t activeLevel = RELAY_ACTIVE_LOW ? LOW : HIGH;
  const uint8_t inactiveLevel = RELAY_ACTIVE_LOW ? HIGH : LOW;
  digitalWrite(pin, on ? activeLevel : inactiveLevel);
}

bool parseRelayState(JsonVariantConst value, bool& on) {
  if (value.is<bool>()) {
    on = value.as<bool>();
    return true;
  }
  if (value.is<int>()) {
    on = value.as<int>() != 0;
    return true;
  }
  if (!value.is<const char*>()) return false;

  String state = value.as<String>();
  state.trim();
  state.toUpperCase();
  if (state == "ON" || state == "1" || state == "TRUE") {
    on = true;
    return true;
  }
  if (state == "OFF" || state == "0" || state == "FALSE") {
    on = false;
    return true;
  }
  return false;
}

void applyCommand(const char* line) {
  JsonDocument command;
  if (deserializeJson(command, line)) {
    Serial.println("[UART] Ignored invalid command JSON");
    return;
  }

  bool requested = false;
  if (parseRelayState(command["relay1"], requested)) {
    pumpOn = requested;
    writeRelay(RELAY_PUMP_PIN, pumpOn);
    Serial.printf("[RELAY] Pump %s\n", pumpOn ? "ON" : "OFF");
  }
  if (parseRelayState(command["relay2"], requested)) {
    secondRelayOn = requested;
    writeRelay(RELAY_SECOND_PIN, secondRelayOn);
    Serial.printf("[RELAY] Relay 2 %s\n", secondRelayOn ? "ON" : "OFF");
  }
}

void readGatewayCommands() {
  while (Serial1.available() > 0) {
    const char incoming = static_cast<char>(Serial1.read());
    if (incoming == '\r') continue;
    if (incoming == '\n') {
      uartLine[uartLength] = '\0';
      if (uartLength > 0) applyCommand(uartLine);
      uartLength = 0;
      continue;
    }
    if (uartLength < UART_LINE_CAPACITY - 1) {
      uartLine[uartLength++] = incoming;
    } else {
      uartLength = 0;
      Serial.println("[UART] Dropped oversized command");
    }
  }
}

float jitter(float amplitude) {
  return static_cast<float>(random(-1000, 1001)) / 1000.0f * amplitude;
}

void sendSimulatedSample() {
  const float ph = constrain(6.1f + jitter(0.16f), 5.6f, 6.5f);
  const float tds = constrain(720.0f + jitter(28.0f), 600.0f, 820.0f);
  const float airTemp = constrain(27.0f + jitter(0.8f), 24.0f, 30.0f);
  const float humidity = constrain(66.0f + jitter(3.0f), 55.0f, 78.0f);
  const float waterTemp = constrain(22.5f + jitter(0.5f), 20.0f, 26.0f);

  JsonDocument sample;
  sample["ph"] = ph;
  sample["tds"] = tds;
  sample["temp"] = airTemp;
  sample["humidity"] = humidity;
  sample["water_temp"] = waterTemp;
  // The API requires this safety input before it will accept pump-start commands.
  sample["water_level_pct"] = 75;
  sample["relay1_actual"] = pumpOn ? 1 : 0;
  sample["relay2_actual"] = secondRelayOn ? 1 : 0;

  serializeJson(sample, Serial1);
  Serial1.println();
  Serial.printf("[SIM] pH %.2f | TDS %.0f ppm | Air %.1f C | RH %.1f%% | Water %.1f C\n",
                ph, tds, airTemp, humidity, waterTemp);
}
}  // namespace

void setup() {
  Serial.begin(115200);
  Serial1.begin(115200, SERIAL_8N1, UART_RX_PIN, UART_TX_PIN);
  Serial1.setTimeout(50);

  digitalWrite(RELAY_PUMP_PIN, RELAY_ACTIVE_LOW ? HIGH : LOW);
  digitalWrite(RELAY_SECOND_PIN, RELAY_ACTIVE_LOW ? HIGH : LOW);
  pinMode(RELAY_PUMP_PIN, OUTPUT);
  pinMode(RELAY_SECOND_PIN, OUTPUT);
  pumpOn = false;
  secondRelayOn = false;

  randomSeed(static_cast<uint32_t>(micros()));
  Serial.println("PSC Farm sensor simulator");
  Serial.printf("UART1: RX GPIO%d, TX GPIO%d | relays: GPIO%d and GPIO%d\n",
                UART_RX_PIN, UART_TX_PIN, RELAY_PUMP_PIN, RELAY_SECOND_PIN);
}

void loop() {
  readGatewayCommands();

  const uint32_t now = millis();
  if (now - lastSampleAt >= SAMPLE_INTERVAL_MS) {
    lastSampleAt = now;
    sendSimulatedSample();
  }
}
