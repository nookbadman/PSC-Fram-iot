#include <Arduino.h>
#include <ArduinoJson.h>
#include <DNSServer.h>
#include <HTTPClient.h>
#include <math.h>
#include <Preferences.h>
#include <WebServer.h>
#include <WiFi.h>
#include <WiFiClientSecure.h>

#include "cloudflare_root_ca.h"
#include "secrets.h"

namespace {
#if defined(PSC_CLASSIC_ESP32) || defined(CONFIG_IDF_TARGET_ESP32)
constexpr int UART_RX_PIN = 32;
constexpr int UART_TX_PIN = 33;
#else
constexpr int UART_RX_PIN = 16;
constexpr int UART_TX_PIN = 17;
#endif
constexpr uint16_t DNS_PORT = 53;
constexpr uint32_t WIFI_CONNECT_TIMEOUT_MS = 15000;
constexpr uint32_t WIFI_RETRY_INTERVAL_MS = 10000;
constexpr uint32_t WIFI_PORTAL_FALLBACK_MS = 60000;
constexpr uint32_t PORTAL_CLOSE_DELAY_MS = 8000;
constexpr uint32_t PROVISION_TIMEOUT_MS = 25000;
constexpr uint32_t POST_INTERVAL_MS = 5000;
constexpr uint32_t HTTP_TIMEOUT_MS = 7000;
constexpr size_t UART_LINE_CAPACITY = 512;

const IPAddress PORTAL_IP(192, 168, 4, 1);
const IPAddress PORTAL_MASK(255, 255, 255, 0);
const char SETUP_PAGE[] PROGMEM = R"HTML(
<!doctype html><html lang="th"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light"><title>ตั้งค่า Wi-Fi | PSC Farm</title>
<style>
:root{font-family:system-ui,"Noto Sans Thai",sans-serif;color:#102f52;background:#eff6fd}
*{box-sizing:border-box}body{margin:0;min-height:100vh;display:grid;place-items:center;padding:20px}
main{width:min(100%,460px);padding:28px;border:1px solid #d6e5f3;border-radius:22px;background:#fff;box-shadow:0 18px 55px #042b5e18}
.mark{display:grid;width:46px;height:46px;place-items:center;border-radius:15px;background:#0076d6;color:#fff;font-weight:700}
h1{margin:22px 0 8px;font-size:1.4rem}p{color:#4a5568;line-height:1.6}
label{display:block;margin-top:18px;font-size:.9rem;font-weight:650}
input{display:block;width:100%;min-height:48px;margin-top:7px;padding:10px 12px;border:1px solid #ccd9e6;border-radius:11px;background:#fcfdff;font:inherit}
input:focus{outline:3px solid #b8dcfa;border-color:#0076d6}
button{width:100%;min-height:50px;margin-top:22px;border:0;border-radius:12px;background:#0076d6;color:#fff;font:inherit;font-weight:700}
button:disabled{opacity:.6}#status{min-height:2.8em;margin-bottom:0;font-size:.9rem}
.hint{margin-top:20px;padding:12px;border-radius:11px;background:#f1f7fd;font-size:.82rem}
</style></head><body><main><div class="mark" aria-hidden="true">PF</div>
<h1>ตั้งค่า Wi-Fi สำหรับ PSC Farm</h1>
<p>กรอก Wi-Fi 2.4 GHz ที่ gateway จะใช้เชื่อมต่ออินเทอร์เน็ต</p>
<form id="wifi-form"><label for="ssid">ชื่อ Wi-Fi (SSID)
<input id="ssid" name="ssid" autocomplete="username" maxlength="32" required></label>
<label for="password">รหัสผ่าน Wi-Fi
<input id="password" name="password" type="password" autocomplete="current-password" maxlength="63"></label>
<button id="submit" type="submit">บันทึกและเชื่อมต่อ</button></form>
<p id="status" role="status" aria-live="polite"></p>
<p class="hint">ถ้าหน้าไม่เปิดอัตโนมัติ ให้เข้า <strong>http://192.168.4.1</strong></p>
</main><script>
const form=document.getElementById("wifi-form"),button=document.getElementById("submit"),statusNode=document.getElementById("status");
const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms));
form.addEventListener("submit",async event=>{event.preventDefault();button.disabled=true;statusNode.textContent="กำลังทดสอบการเชื่อมต่อ...";
try{const body=new URLSearchParams();new FormData(form).forEach((value,key)=>body.append(key,String(value)));
const response=await fetch("/save",{method:"POST",headers:{"Content-Type":"application/x-www-form-urlencoded"},body});
if(!response.ok)throw new Error("ส่งข้อมูลตั้งค่าไม่สำเร็จ");
for(let i=0;i<30;i++){const result=await fetch("/status",{cache:"no-store"}).then(r=>r.json());
if(result.state==="connected"){statusNode.textContent="เชื่อมต่อสำเร็จ กำลังเริ่มระบบฟาร์ม";return;}
if(result.state==="failed"){statusNode.textContent="เชื่อมต่อไม่สำเร็จ ตรวจชื่อ Wi-Fi และรหัสผ่าน";button.disabled=false;return;}
await wait(1000)}statusNode.textContent="ยังเชื่อมต่อไม่สำเร็จ ลองตรวจสอบสัญญาณและรหัสผ่าน";button.disabled=false;
}catch(error){statusNode.textContent=error.message||"เกิดข้อผิดพลาด กรุณาลองใหม่";button.disabled=false}});
</script></body></html>
)HTML";

enum class ProvisionState : uint8_t { Idle, Connecting, Connected, Failed };

HardwareSerial SensorBus(1);
DNSServer dnsServer;
WebServer portalServer(80);
char uartLine[UART_LINE_CAPACITY];
size_t uartLength = 0;
String savedSsid;
String savedPassword;
String pendingSsid;
String pendingPassword;
String latestSensorLine;
uint32_t lastWifiAttemptAt = 0;
uint32_t wifiDisconnectedSince = 0;
uint32_t provisionStartedAt = 0;
uint32_t portalCloseAt = 0;
uint32_t lastPostAttemptAt = 0;
bool wifiDisconnectTimerActive = false;
bool wifiConnectPending = false;
bool wifiWasConnected = false;
bool portalActive = false;
bool portalRoutesConfigured = false;
bool telemetryPending = false;
bool hasPostAttempted = false;
ProvisionState provisionState = ProvisionState::Idle;

float readNumber(JsonVariantConst value) {
  if (value.isNull()) return 0.0f;
  const float number = value.as<float>();
  return isfinite(number) ? number : 0.0f;
}

bool relayIsOn(JsonVariantConst value) {
  if (value.is<bool>()) return value.as<bool>();
  if (value.is<int>()) return value.as<int>() != 0;
  if (!value.is<const char*>()) return false;
  String state = value.as<String>();
  state.trim();
  state.toUpperCase();
  return state == "ON" || state == "1" || state == "TRUE";
}

bool loadSavedWifi() {
  Preferences preferences;
  if (!preferences.begin("psc-wifi", true)) return false;
  savedSsid = preferences.getString("ssid", "");
  savedPassword = preferences.getString("password", "");
  preferences.end();
  return !savedSsid.isEmpty();
}

bool saveWifi(const String& ssid, const String& password) {
  Preferences preferences;
  if (!preferences.begin("psc-wifi", false)) return false;
  preferences.putString("ssid", ssid);
  preferences.putString("password", password);
  preferences.end();
  savedSsid = ssid;
  savedPassword = password;
  return true;
}

void sendPortalState(const char* state, int statusCode = 200) {
  char body[40];
  snprintf(body, sizeof(body), "{\"state\":\"%s\"}", state);
  portalServer.sendHeader("Cache-Control", "no-store");
  portalServer.send(statusCode, "application/json", body);
}

void redirectToPortal() {
  portalServer.sendHeader("Location", "http://192.168.4.1/", true);
  portalServer.send(302, "text/plain", "");
}

void handleWifiSave() {
  String ssid = portalServer.arg("ssid");
  const String password = portalServer.arg("password");
  ssid.trim();
  if (ssid.isEmpty() || ssid.length() > 32 || password.length() > 63) {
    sendPortalState("invalid", 400);
    return;
  }

  pendingSsid = ssid;
  pendingPassword = password;
  provisionState = ProvisionState::Connecting;
  provisionStartedAt = millis();
  portalCloseAt = 0;
  WiFi.mode(WIFI_AP_STA);
  WiFi.disconnect(false, false);
  WiFi.begin(pendingSsid.c_str(), pendingPassword.c_str());
  sendPortalState("connecting", 202);
}

void configurePortalRoutes() {
  if (portalRoutesConfigured) return;
  portalServer.on("/", HTTP_GET, []() {
    portalServer.sendHeader("Cache-Control", "no-store");
    portalServer.send_P(200, "text/html; charset=utf-8", SETUP_PAGE);
  });
  portalServer.on("/save", HTTP_POST, handleWifiSave);
  portalServer.on("/status", HTTP_GET, []() {
    switch (provisionState) {
      case ProvisionState::Connecting: sendPortalState("connecting"); break;
      case ProvisionState::Connected: sendPortalState("connected"); break;
      case ProvisionState::Failed: sendPortalState("failed"); break;
      default: sendPortalState("idle"); break;
    }
  });
  portalServer.on("/generate_204", HTTP_GET, redirectToPortal);
  portalServer.on("/gen_204", HTTP_GET, redirectToPortal);
  portalServer.on("/hotspot-detect.html", HTTP_GET, redirectToPortal);
  portalServer.on("/connecttest.txt", HTTP_GET, redirectToPortal);
  portalServer.on("/ncsi.txt", HTTP_GET, redirectToPortal);
  portalServer.onNotFound(redirectToPortal);
  portalRoutesConfigured = true;
}

void startCaptivePortal() {
  if (portalActive) return;
  WiFi.mode(WIFI_AP_STA);
  WiFi.setAutoReconnect(true);
  WiFi.softAPConfig(PORTAL_IP, PORTAL_IP, PORTAL_MASK);

  char suffix[5];
  snprintf(suffix, sizeof(suffix), "%04X", static_cast<unsigned int>(ESP.getEfuseMac() & 0xFFFF));
  const String apName = String("PSC-Farm-Setup-") + suffix;

  if (!WiFi.softAP(apName.c_str())) {
    Serial.println("[Wi-Fi setup] Could not start setup access point");
    return;
  }
  configurePortalRoutes();
  dnsServer.start(DNS_PORT, "*", PORTAL_IP);
  portalServer.begin();
  portalActive = true;
  provisionState = ProvisionState::Idle;
  portalCloseAt = 0;
  wifiConnectPending = false;
  wifiDisconnectTimerActive = false;
  Serial.println("[Wi-Fi setup] Captive portal is ready");
  Serial.printf("[Wi-Fi setup] Network: %s\n", apName.c_str());
  Serial.println("[Wi-Fi setup] Open network; no password required");
  Serial.println("[Wi-Fi setup] Open http://192.168.4.1 if needed; press 'w' here to reopen");
}

void stopCaptivePortal() {
  dnsServer.stop();
  portalServer.stop();
  WiFi.softAPdisconnect(false);
  WiFi.mode(WIFI_STA);
  portalActive = false;
  portalCloseAt = 0;
  provisionState = ProvisionState::Idle;
  if (WiFi.status() != WL_CONNECTED && !savedSsid.isEmpty()) {
    WiFi.begin(savedSsid.c_str(), savedPassword.c_str());
    lastWifiAttemptAt = millis();
  }
  Serial.println("[Wi-Fi setup] Portal closed; gateway running");
}

void processWifiProvisioning() {
  if (provisionState != ProvisionState::Connecting) return;
  if (WiFi.status() == WL_CONNECTED && WiFi.SSID() == pendingSsid) {
    if (!saveWifi(pendingSsid, pendingPassword)) {
      WiFi.disconnect(false, false);
      provisionState = ProvisionState::Failed;
      Serial.println("[Wi-Fi setup] Could not save credentials");
      return;
    }
    provisionState = ProvisionState::Connected;
    portalCloseAt = millis() + PORTAL_CLOSE_DELAY_MS;
    wifiDisconnectTimerActive = false;
    wifiConnectPending = false;
    wifiWasConnected = true;
    Serial.printf("[Wi-Fi] Connected to %s\n", savedSsid.c_str());
    Serial.printf("[Wi-Fi] IP: %s, RSSI: %d dBm\n", WiFi.localIP().toString().c_str(), WiFi.RSSI());
    return;
  }
  if (millis() - provisionStartedAt >= PROVISION_TIMEOUT_MS) {
    WiFi.disconnect(false, false);
    provisionState = ProvisionState::Failed;
    Serial.println("[Wi-Fi setup] Timed out; portal remains open");
  }
}

void serviceCaptivePortal() {
  dnsServer.processNextRequest();
  portalServer.handleClient();
  processWifiProvisioning();
  if (portalCloseAt != 0 && static_cast<int32_t>(millis() - portalCloseAt) >= 0) {
    stopCaptivePortal();
  }
}

void sendRelayCommand(bool relay1On, bool relay2On) {
  JsonDocument command;
  command["relay1"] = relay1On ? "ON" : "OFF";
  command["relay2"] = relay2On ? "ON" : "OFF";
  serializeJson(command, SensorBus);
  SensorBus.println();
}

bool postTelemetry(const char* line) {
  JsonDocument sensors;
  const DeserializationError parseError = deserializeJson(sensors, line);
  if (parseError) {
    Serial.printf("[UART] Invalid sensor JSON: %s\n", parseError.c_str());
    return false;
  }
  if (WiFi.status() != WL_CONNECTED || portalActive) return false;

  JsonVariantConst humidityValue = sensors["humidity"];
  if (humidityValue.isNull()) humidityValue = sensors["hum"];
  const bool relay1Actual = sensors["relay1_actual"].isNull()
      ? relayIsOn(sensors["relay1"]) : relayIsOn(sensors["relay1_actual"]);
  const bool relay2Actual = sensors["relay2_actual"].isNull()
      ? relayIsOn(sensors["relay2"]) : relayIsOn(sensors["relay2_actual"]);

  JsonDocument payload;
  payload["device_id"] = DEVICE_ID;
  payload["type"] = "sensor_data";
  JsonObject data = payload["data"].to<JsonObject>();
  data["temp"] = readNumber(sensors["temp"]);
  data["humidity"] = readNumber(humidityValue);
  data["water_temp"] = readNumber(sensors["water_temp"]);
  data["ph"] = readNumber(sensors["ph"]);
  data["tds"] = readNumber(sensors["tds"]);
  data["relay1_actual"] = relay1Actual ? 1 : 0;
  data["relay2_actual"] = relay2Actual ? 1 : 0;
  if (!sensors["water_level_pct"].isNull()) {
    data["water_level_pct"] = readNumber(sensors["water_level_pct"]);
  }

  String requestBody;
  serializeJson(payload, requestBody);
  WiFiClientSecure client;
  client.setCACert(kCloudflareRootCa);
  HTTPClient http;
  http.setTimeout(HTTP_TIMEOUT_MS);
  if (!http.begin(client, CF_TELEMETRY_URL)) {
    Serial.println("[Cloudflare] Could not initialize HTTPS");
    return false;
  }
  http.addHeader("Content-Type", "application/json");
  http.addHeader("Accept", "application/json");
  http.addHeader("X-Device-Token", DEVICE_TOKEN);
  const int statusCode = http.POST(requestBody);
  if (statusCode < 200 || statusCode >= 300) {
    if (statusCode < 0) {
      Serial.printf("[Cloudflare] HTTPS error: %s\n", HTTPClient::errorToString(statusCode).c_str());
    } else {
      Serial.printf("[Cloudflare] HTTP %d: %s\n", statusCode, http.getString().c_str());
    }
    http.end();
    return false;
  }

  JsonDocument response;
  const String responseBody = http.getString();
  http.end();
  if (deserializeJson(response, responseBody) || (response["s"] | 0) != 1) {
    Serial.println("[Cloudflare] Unexpected telemetry response");
    return false;
  }
  const bool relay1Desired = (response["r"] | 0) == 1;
  const bool relay2Desired = response["r2"].isNull()
      ? relay2Actual : (response["r2"] | 0) == 1;
  sendRelayCommand(relay1Desired, relay2Desired);
  Serial.printf("[Cloudflare] Accepted sample; pump=%s relay2=%s\n",
                relay1Desired ? "ON" : "OFF", relay2Desired ? "ON" : "OFF");
  return true;
}

void readSensorLines() {
  while (SensorBus.available() > 0) {
    const char incoming = static_cast<char>(SensorBus.read());
    if (incoming == '\r') continue;
    if (incoming == '\n') {
      uartLine[uartLength] = '\0';
      if (uartLength > 0) {
        latestSensorLine = uartLine;
        telemetryPending = true;
        Serial.printf("[UART] Sensor sample received (%u bytes)\n",
                      static_cast<unsigned int>(uartLength));
      }
      uartLength = 0;
      continue;
    }
    if (uartLength < UART_LINE_CAPACITY - 1) {
      uartLine[uartLength++] = incoming;
    } else {
      uartLength = 0;
      Serial.println("[UART] Dropped oversized sensor sample");
    }
  }
}

void beginSavedWifiConnection() {
  WiFi.mode(WIFI_STA);
  WiFi.setAutoReconnect(true);
  WiFi.persistent(false);
  WiFi.begin(savedSsid.c_str(), savedPassword.c_str());
  lastWifiAttemptAt = millis();
  wifiDisconnectedSince = lastWifiAttemptAt;
  wifiDisconnectTimerActive = true;
  wifiConnectPending = true;
  wifiWasConnected = false;
  Serial.printf("[Wi-Fi] Connecting to saved network %s\n", savedSsid.c_str());
}

void maintainWifi() {
  if (portalActive) return;
  if (WiFi.status() == WL_CONNECTED) {
    if (!wifiWasConnected) {
      Serial.printf("[Wi-Fi] Connected to %s\n", WiFi.SSID().c_str());
      Serial.printf("[Wi-Fi] IP: %s, RSSI: %d dBm\n", WiFi.localIP().toString().c_str(), WiFi.RSSI());
      wifiWasConnected = true;
    }
    wifiConnectPending = false;
    wifiDisconnectTimerActive = false;
    return;
  }

  if (wifiWasConnected) {
    Serial.printf("[Wi-Fi] Connection lost (status %d)\n", static_cast<int>(WiFi.status()));
    wifiWasConnected = false;
  }

  const uint32_t now = millis();
  if (!wifiDisconnectTimerActive) {
    wifiDisconnectTimerActive = true;
    wifiDisconnectedSince = now;
  }
  if (wifiConnectPending && now - lastWifiAttemptAt >= WIFI_CONNECT_TIMEOUT_MS) {
    wifiConnectPending = false;
    Serial.println("[Wi-Fi] Saved network unavailable; opening setup portal");
    startCaptivePortal();
    return;
  }
  if (!savedSsid.isEmpty() && now - lastWifiAttemptAt >= WIFI_RETRY_INTERVAL_MS) {
    lastWifiAttemptAt = now;
    WiFi.reconnect();
    Serial.println("[Wi-Fi] Reconnecting...");
  }
  if (now - wifiDisconnectedSince >= WIFI_PORTAL_FALLBACK_MS) {
    Serial.println("[Wi-Fi] Offline too long; opening setup portal");
    startCaptivePortal();
  }
}

void processSerialSetupCommand() {
  while (Serial.available() > 0) {
    const char command = static_cast<char>(Serial.read());
    if (command == 'w' || command == 'W') {
      startCaptivePortal();
      return;
    }
  }
}
}  // namespace

void setup() {
  Serial.begin(115200);
  SensorBus.begin(115200, SERIAL_8N1, UART_RX_PIN, UART_TX_PIN);
  SensorBus.setTimeout(50);
  WiFi.persistent(false);
  Serial.println("PSC Farm Cloudflare gateway");
  Serial.printf("UART1: RX GPIO%d, TX GPIO%d\n", UART_RX_PIN, UART_TX_PIN);
  Serial.printf("Device ID: %s\n", DEVICE_ID);

  if (loadSavedWifi()) beginSavedWifiConnection();
  else startCaptivePortal();
}

void loop() {
  processSerialSetupCommand();
  readSensorLines();
  if (portalActive) serviceCaptivePortal();
  maintainWifi();

  const uint32_t now = millis();
  if (telemetryPending && WiFi.status() == WL_CONNECTED && !portalActive
      && (!hasPostAttempted || now - lastPostAttemptAt >= POST_INTERVAL_MS)) {
    hasPostAttempted = true;
    lastPostAttemptAt = now;
    if (postTelemetry(latestSensorLine.c_str())) telemetryPending = false;
  }
}
