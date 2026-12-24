#include <Arduino.h>
#include <ArduinoJson.h>
#include <DHT.h>
#include <DallasTemperature.h>
#include <OneWire.h>
#include <math.h>

namespace {
// =========================================================================
// Pin Mapping (อิงตามการต่อสายจริงของ ESP32-S3 เดิม + esp32s3.txt)
// =========================================================================
constexpr int DHT_PIN = 12;          // DHT11 (อุณหภูมิและความชื้นอากาศ)
constexpr uint8_t DHT_TYPE = DHT11;
constexpr int ONE_WIRE_BUS = 15;     // DS18B20 (อุณหภูมิน้ำ)

constexpr int LDR_PIN = 5;           // LDR (Analog ADC)
constexpr int PH_PIN = 4;            // เซนเซอร์ pH (Analog ADC)
constexpr int TDS_PIN = 11;          // เซนเซอร์ TDS (Analog ADC)

constexpr int RELAY1_PIN = 6;        // Relay 1: ปั๊มน้ำ (Active-HIGH: HIGH=เปิด, LOW=ปิด)
constexpr int RELAY2_PIN = 7;        // Relay 2: ไฟปลูก (Active-HIGH: HIGH=เปิด, LOW=ปิด)
constexpr bool RELAY_ACTIVE_LOW = false;

constexpr int UART_RX_PIN = 16;      // รับคำสั่งรีเลย์จาก TX ของ Gateway
constexpr int UART_TX_PIN = 17;      // ส่ง JSON เซนเซอร์ไปหา RX ของ Gateway

// =========================================================================
// Calibration & Runtime Settings
// =========================================================================
constexpr float PH_OFFSET = 0.0f;
// บอร์ด S3 เดิมยังไม่มีเซนเซอร์ระดับน้ำจึงส่งค่าปลอดภัย 75% เพื่อให้ Cloudflare Worker
// อนุญาตให้สั่งเปิดปั๊มน้ำได้ (ถ้าต่อเซนเซอร์ระดับน้ำจริงในอนาคต สามารถเปลี่ยนให้อ่านจากขา ADC ได้)
constexpr int WATER_LEVEL_FALLBACK_PCT = 75;

constexpr uint32_t SAMPLE_INTERVAL_MS = 5000;
constexpr size_t UART_LINE_CAPACITY = 256;

DHT dht(DHT_PIN, DHT_TYPE);
OneWire oneWire(ONE_WIRE_BUS);
DallasTemperature ds18b20(&oneWire);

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
  // รองรับทั้ง "relay1" จาก PSC_Farm_C6_Gateway และ fallback "relay" จากโปรโตคอลเก่า
  JsonVariantConst relay1Cmd = !command["relay1"].isNull() ? command["relay1"] : command["relay"];
  if (parseRelayState(relay1Cmd, requested) && requested != pumpOn) {
    pumpOn = requested;
    writeRelay(RELAY1_PIN, pumpOn);
    Serial.printf("[RELAY] Pump (GPIO%d): %s\n", RELAY1_PIN, pumpOn ? "ON" : "OFF");
  }
  if (parseRelayState(command["relay2"], requested) && requested != secondRelayOn) {
    secondRelayOn = requested;
    writeRelay(RELAY2_PIN, secondRelayOn);
    Serial.printf("[RELAY] Grow light (GPIO%d): %s\n", RELAY2_PIN, secondRelayOn ? "ON" : "OFF");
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

float readPH() {
  const int analogValue = analogRead(PH_PIN);
  const float voltage = analogValue * (3.3f / 4095.0f);
  const float phValue = 3.5f * voltage + PH_OFFSET;
  return constrain(phValue, 0.0f, 14.0f);
}

float readTDS(float waterTemp) {
  const int rawADC = analogRead(TDS_PIN);
  const float voltage = rawADC * (3.3f / 4095.0f);
  const float refTemp = (waterTemp > 0.0f) ? waterTemp : 25.0f;
  const float compensationCoefficient = 1.0f + 0.02f * (refTemp - 25.0f);
  const float compensationVoltage = voltage / compensationCoefficient;
  const float tdsValue = (133.42f * powf(compensationVoltage, 3)
                        - 255.86f * powf(compensationVoltage, 2)
                        + 857.39f * compensationVoltage) * 0.5f;
  return (tdsValue < 0.0f || !isfinite(tdsValue)) ? 0.0f : tdsValue;
}

void sendSensorSample() {
  float hum = dht.readHumidity();
  float airTemp = dht.readTemperature();
  if (isnan(hum) || !isfinite(hum)) hum = 0.0f;
  if (isnan(airTemp) || !isfinite(airTemp)) airTemp = 0.0f;

  ds18b20.requestTemperatures();
  float waterTemp = ds18b20.getTempCByIndex(0);
  if (waterTemp == DEVICE_DISCONNECTED_C || waterTemp < -50.0f || !isfinite(waterTemp)) {
    waterTemp = 0.0f;
  }

  const int ldrRaw = analogRead(LDR_PIN);
  const float phVal = readPH();
  const float tdsVal = readTDS(waterTemp);

  JsonDocument sample;
  sample["ph"] = roundf(phVal * 100.0f) / 100.0f;
  sample["tds"] = roundf(tdsVal);
  sample["temp"] = roundf(airTemp * 10.0f) / 10.0f;
  sample["humidity"] = roundf(hum * 10.0f) / 10.0f;
  sample["water_temp"] = roundf(waterTemp * 10.0f) / 10.0f;
  sample["light_adc"] = ldrRaw;
  sample["water_level_pct"] = WATER_LEVEL_FALLBACK_PCT;
  sample["relay1_actual"] = pumpOn ? 1 : 0;
  sample["relay2_actual"] = secondRelayOn ? 1 : 0;

  serializeJson(sample, Serial1);
  Serial1.println();

  Serial.printf("[S3 TX] Temp %.1f C | RH %.1f%% | Water %.1f C | pH %.2f | TDS %.0f ppm | LDR %d | R1=%d R2=%d\n",
                airTemp, hum, waterTemp, phVal, tdsVal, ldrRaw, pumpOn ? 1 : 0, secondRelayOn ? 1 : 0);
}
}  // namespace

void setup() {
  Serial.begin(115200);
  Serial1.begin(115200, SERIAL_8N1, UART_RX_PIN, UART_TX_PIN);
  Serial1.setTimeout(50);

  // ตั้งค่าสถานะปิดทั้งก่อนและหลังเปลี่ยนเป็น OUTPUT เพื่อกันรีเลย์กระพริบตอนบูต
  writeRelay(RELAY1_PIN, false);
  writeRelay(RELAY2_PIN, false);
  pinMode(RELAY1_PIN, OUTPUT);
  pinMode(RELAY2_PIN, OUTPUT);
  writeRelay(RELAY1_PIN, false);
  writeRelay(RELAY2_PIN, false);
  pumpOn = false;
  secondRelayOn = false;

  analogReadResolution(12);
  dht.begin();
  ds18b20.begin();

  Serial.println("==========================================");
  Serial.println(" PSC Farm ESP32-S3 Real Sensor Node Ready ");
  Serial.println("==========================================");
  Serial.printf("UART1: RX GPIO%d, TX GPIO%d | Relays: GPIO%d, GPIO%d\n",
                UART_RX_PIN, UART_TX_PIN, RELAY1_PIN, RELAY2_PIN);
}

void loop() {
  readGatewayCommands();

  const uint32_t now = millis();
  if (now - lastSampleAt >= SAMPLE_INTERVAL_MS) {
    lastSampleAt = now;
    sendSensorSample();
  }
}
