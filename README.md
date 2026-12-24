<p align="center">
  <img src="docs/assets/banner.svg" alt="PSC Farm IoT Banner" width="100%" />
</p>

<h1 align="center">PSC Farm IoT — ระบบโรงเรือนไฮโดรโปนิกส์อัจฉริยะ</h1>

<p align="center">
  ระบบติดตามคุณภาพน้ำ สภาพอากาศ และสั่งงานปั๊มน้ำ-ไฟปลูกแบบเรียลไทม์บน <strong>Cloudflare Edge Stack</strong><br/>
  เขียนทั้งฝั่ง Backend API, Shared Domain Logic และ Frontend SPA ด้วย <strong>Rust + WebAssembly</strong> พร้อมเฟิร์มแวร์ <strong>ESP32-S3 + ESP32-C6</strong>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-WASM-orange?logo=rust&logoColor=white" alt="Rust WASM" />
  <img src="https://img.shields.io/badge/Cloudflare-Workers%20%7C%20Pages%20%7C%20D1%20%7C%20KV%20%7C%20AI-F38020?logo=cloudflare&logoColor=white" alt="Cloudflare Stack" />
  <img src="https://img.shields.io/badge/ESP32--S3%20%2B%20C6-Arduino%20%2F%20PlatformIO-00979D?logo=espressif&logoColor=white" alt="ESP32" />
  <img src="https://img.shields.io/badge/Auth-Google%20Identity%20Services-4285F4?logo=google&logoColor=white" alt="Google Identity Services" />
</p>

---

## 🌐 Live Deployment

- **Web Dashboard (Cloudflare Pages):** `https://psc-farm-iot.pages.dev`
- **Backend API (Cloudflare Workers):** Deploy ด้วย `wrangler.jsonc` ของบัญชีคุณเอง (อ้างอิงจาก `wrangler.example.jsonc`)

---

## 📸 ตัวอย่างชิ้นงานจริง (Showcase)

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/showcase-control-box.jpg" alt="ตู้ควบคุม ESP32-S3, Gateway และเซนเซอร์" width="100%" /><br/>
      <sub><strong>ตู้ควบคุมหลัก (Control Box)</strong> — ESP32-S3 + Gateway, รีเลย์ 3 ช่อง, โมดูล pH/TDS และ Buck Converter</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/showcase-solar-power.jpg" alt="ตู้ระบบไฟพลังงานแสงอาทิตย์ 12V" width="100%" /><br/>
      <sub><strong>ระบบพลังงานแสงอาทิตย์</strong> — Solar Charge Controller พร้อมแบตเตอรี่ลิเธียม 12V 15A</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/showcase-hydroponics-1.jpg" alt="รางปลูกผักไฮโดรโปนิกส์พร้อมสแลนพรางแสง" width="100%" /><br/>
      <sub><strong>โครงสร้างโรงเรือนไฮโดรโปนิกส์</strong> — รางปลูก NFT พร้อมโครงสแลนพรางแสง</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/showcase-hydroponics-2.jpg" alt="ผลผลิตผักสลัดกรีนโอ๊คและเรดโอ๊ค" width="100%" /><br/>
      <sub><strong>ผลผลิตจริงในระบบ</strong> — ผักสลัดกรีนโอ๊คและเรดโอ๊คที่ควบคุมด้วย PSC Farm IoT</sub>
    </td>
  </tr>
</table>

---

## ✨ ฟีเจอร์หลัก

- **Real-time Sensor Dashboard (SPA):** หน้าเว็บ Single Page Application (`public/index.html` + Rust WASM + Alpine.js) แสดงค่า **pH น้ำ, ธาตุอาหาร (TDS), อุณหภูมิอากาศ, ความชื้นอากาศ และอุณหภูมิน้ำ** พร้อมกราฟประวัติย้อนหลังและสถานะออนไลน์/ออฟไลน์แบบ Mobile-First
- **AI Farm Insight (Workers AI):** แปลงสถานะเซนเซอร์และข้อผิดพลาดของระบบให้เป็นคำแนะนำภาษาไทยสั้นกระชับ 1 ประโยค (≤ 38 คำ, ไร้ศัพท์เทคนิค) พร้อมระบบ Cache บน Workers KV
- **Natural Language to Action (สั่งปั๊มด้วยภาษาคน):** พิมพ์คำสั่งภาษาไทย เช่น `"เปิดปั๊ม 10 นาทีแล้วปิด"` หรือ `"ตั้งออโต้ เปิด 20 พัก 10"` ให้ **Cloudflare Workers AI** แปลงเป็น Structured JSON เพื่อควบคุมปั๊มน้ำและรอบอัตโนมัติ
- **Pump Safety Guard:** ตรวจสอบระดับน้ำขั้นต่ำ (`water_level_min_pct`) และสถานะออนไลน์ของบอร์ดก่อนอนุญาตให้สั่งเปิดปั๊มน้ำ ป้องกันปั๊มเดินตัวเปล่า
- **Google Identity Services + RBAC:** ล็อกอินด้วย Google ID Token (ตรวจสอบลายเซ็น RS256 ฝั่ง Worker) พร้อมระบบอนุมัติผู้ใช้งาน (`pending` → `approved` / `blocked`) และสิทธิ์ `admin` / `temp_admin` / `user`
- **Two-Board ESP32 Architecture:** แยกหน้าที่ชัดเจนระหว่าง **ESP32-S3 (Sensor & Relay Node)** และ **ESP32-C6 / ESP32 Dev Module (Wi-Fi Gateway + Captive Portal)** สื่อสารกันผ่าน UART1

---

## 🏗️ สถาปัตยกรรมระบบ (Architecture)

```mermaid
flowchart LR
    subgraph Field["🌱 โรงเรือน (Hardware)"]
        S3["ESP32-S3<br/>DHT11 · DS18B20 · pH · TDS · LDR<br/>Relay 1 (Pump) · Relay 2"]
        C6["ESP32-C6 / ESP32<br/>Wi-Fi Gateway + Captive Portal"]
        S3 <-->|"UART1 (115200)<br/>JSON Telemetry / Relay Cmd"| C6
    end

    subgraph CF["☁️ Cloudflare Edge Stack (Rust + WASM)"]
        Pages["Cloudflare Pages<br/>SPA HTML + Semantic CSS + WASM"]
        Worker["Cloudflare Workers (Rust)<br/>REST API · Auth · Safety · Cron Eval"]
        D1[("Cloudflare D1<br/>SQLite: users, sensors,<br/>farm_settings, device_state, logs")]
        KV[("Workers KV<br/>telemetry:latest, pump:command,<br/>ai:insight cache")]
        AI["Cloudflare Workers AI<br/>Gemma-3 / Llama-3.1"]
    end

    User["👤 ผู้ดูแลฟาร์ม<br/>Desktop / Mobile"] -->|HTTPS + Google ID Token| Pages
    Pages -->|JSON API + ETag| Worker
    C6 -->|"HTTPS POST /api/telemetry<br/>X-Device-Token"| Worker
    Worker <--> D1
    Worker <--> KV
    Worker <--> AI
```

<p align="center">
  <img src="docs/assets/i-love-cloudflare.jpg" alt="I Love Cloudflare" width="320" />
</p>

---

## 📁 โครงสร้างโปรเจกต์

```text
PSC-Fram-iot/
├── Cargo.toml                         # Rust Workspace (shared, worker, frontend)
├── wrangler.example.jsonc             # Template สำหรับ Cloudflare Workers, D1, KV, AI (คัดลอกเป็น wrangler.jsonc)
├── package.json                       # Scripts build / deploy / test
├── schema.sql                         # SQLite D1 schema หลัก
├── migrations/                        # D1 migrations (0001–0003)
├── crates/
│   ├── shared/                        # โค้ด Rust ใช้ร่วมกัน (models, safety, AI JSON parser, insight, telemetry)
│   ├── worker/                        # Cloudflare Worker Backend API (Rust -> WASM)
│   └── frontend/                      # SPA Controller & DOM/Router (Rust -> wasm-pack)
├── public/
│   ├── index.html                     # Unified SPA (Dashboard, Users, Logs, Settings, Login)
│   ├── _headers                       # Cache-Control headers สำหรับ Cloudflare Pages
│   ├── assets/                        # SVG logos & icons (site-logo.svg, favicon.svg, ...)
│   └── css/                           # Semantic CSS (Separation of Concerns: Tokens, Base, Layout, Components, States)
├── firmware/
│   ├── esp32s3-real-sensors/          # PlatformIO: โค้ด ESP32-S3 อ่านเซนเซอร์จริง + คุมรีเลย์
│   ├── esp32c6-cloudflare-gateway/    # PlatformIO: โค้ด Gateway ส่ง HTTPS ขึ้น Cloudflare + Captive Portal
│   ├── esp32s3-sensor-simulator/      # PlatformIO: โค้ดจำลองเซนเซอร์สำหรับทดสอบ
│   └── arduino/                       # โค้ด .ino พร้อมเปิดใน Arduino IDE (S3 Sensors & C6 Gateway)
├── tests/
│   └── firmware.test.mjs              # Contract tests ตรวจสอบเฟิร์มแวร์กับ API
└── docs/
    └── assets/                        # Banner SVG และรูปประกอบ README
```

---

## 🗄️ ฐานข้อมูล (Cloudflare D1 & KV)

### ตารางใน Cloudflare D1 (`schema.sql`)

| ตาราง | หน้าที่ |
| :--- | :--- |
| `users` | เก็บข้อมูลผู้ใช้จาก Google Sign-In, สิทธิ์ (`admin` / `temp_admin` / `user`), สถานะ (`pending` / `approved` / `blocked` / `deleted`) |
| `sensors` | บันทึกค่าเซนเซอร์ย้อนหลัง (`temp`, `humidity`, `water_temp`, `light_adc`, `ph`, `tds`, `water_level_pct`, `relay1_actual`, `relay2_actual`) |
| `farm_settings` | เก็บค่าช่วงเป้าหมาย (pH, TDS, น้ำ, แสง, ระดับน้ำขั้นต่ำ) เป็น JSON |
| `device_state` | เก็บคำสั่งรีเลย์เป้าหมายล่าสุด (`relay1_desired`, `relay2_desired`) |
| `logs` | บันทึก Audit Logs ของการสั่งรีเลย์, AI Command, แก้ไขตั้งค่า และอนุมัติผู้ใช้ |

### Workers KV Keys (`FARM_KV`)

- `telemetry:latest` — แคชค่าเซนเซอร์ล่าสุด (TTL 24 ชม.)
- `pump:command` — แผนคำสั่งปั๊มน้ำล่าสุดจากปุ่มหรือ AI (โหมด `manual` / `auto` + เวลาหมดอายุ)
- `relay1:desired`, `relay2:desired` — สำเนาสถานะเป้าหมายรีเลย์
- `ai:insight:v2:<signature>` — แคชข้อความวิเคราะห์จาก Workers AI (TTL 30 นาที)

---

## 🔌 REST API Endpoints (`crates/worker`)

| Method | Path | สิทธิ์การเข้าถึง | คำอธิบาย |
| :--- | :--- | :--- | :--- |
| `GET` | `/api/config` | Public | ดึง `googleClientId` สำหรับปุ่ม Google Sign-In |
| `POST` | `/api/auth/google` | Google ID Token | ยืนยันตัวตนและลงทะเบียน/อัปเดตโปรไฟล์ใน D1 |
| `GET` | `/api/me` | Authenticated | ตรวจสอบโปรไฟล์และสถานะการอนุมัติของผู้ใช้ปัจจุบัน |
| `POST` | `/api/telemetry` | `X-Device-Token` | รับข้อมูลเซนเซอร์จาก ESP32 Gateway และส่งคำสั่งรีเลย์กลับ `{"s":1,"r":0|1,"r2":0|1,"t":...}` |
| `GET` | `/api/telemetry` | Approved | ดึงค่าเซนเซอร์ล่าสุด + สถานะรีเลย์ + แผนปั๊มน้ำ (รองรับ `ETag` / `304`) |
| `GET` | `/api/sensors/history` | Approved | ดึงข้อมูลย้อนหลังสำหรับกราฟเซนเซอร์ |
| `GET` | `/api/ai/insight` | Approved | วิเคราะห์สถานะฟาร์มเป็นประโยคภาษาไทยสั้นๆ ด้วย Workers AI |
| `POST` | `/api/ai/command` | Admin | แปลงคำสั่งภาษาไทยด้วย Workers AI เป็น JSON สั่งงานปั๊มน้ำ |
| `POST` | `/api/relay` | Admin | สั่งเปิด/ปิด `relay1` (ปั๊มน้ำ) หรือ `relay2` (ไฟปลูก) พร้อมเช็ก Pump Safety |
| `GET` / `PATCH` | `/api/settings` | Approved / Admin | อ่านและบันทึกค่าช่วงเป้าหมายของฟาร์ม |
| `GET` | `/api/logs` | Approved | ดูประวัติเหตุการณ์ย้อนหลัง |
| `GET` / `PATCH` | `/api/users`, `/api/users/:id` | Admin | จัดการสิทธิ์และอนุมัติผู้ใช้งาน |

---

## 🔧 การต่อสายฮาร์ดแวร์ (Hardware Wiring)

### 1. ESP32-S3 Sensor Node (`firmware/esp32s3-real-sensors`)

| อุปกรณ์ / เซนเซอร์ | ขา ESP32-S3 | หมายเหตุ |
| :--- | :--- | :--- |
| DHT11 (อุณหภูมิ/ความชื้นอากาศ) | `GPIO 12` | Digital |
| DS18B20 (อุณหภูมิน้ำ) | `GPIO 15` | 1-Wire |
| LDR (แสงสว่าง) | `GPIO 5` | Analog ADC |
| pH Sensor | `GPIO 4` | Analog ADC |
| TDS Sensor | `GPIO 11` | Analog ADC |
| Relay 1 (ปั๊มน้ำ) | `GPIO 6` | Output (Active-HIGH) |
| Relay 2 (ไฟปลูก) | `GPIO 7` | Output (Active-HIGH) |
| UART1 RX / TX (เชื่อม Gateway) | `GPIO 16` (RX) / `GPIO 17` (TX) | 115200 bps, ต่อ `GND` ร่วมกัน |

### 2. การต่อโมดูลรีเลย์ 3 ช่อง (`SRD-05VDC-SL-C` แบบมี `RGND`)

- **ฝั่งสัญญาณ (ESP32-S3):** `GPIO 6 → CH1`, `GND → GND`
- **ฝั่งไฟเลี้ยงคอยล์ (แนะนำแยกอะแดปเตอร์ 5V ≥ 1A):** `5V (+) → VCC`, `5V (-) → RGND` *(บอร์ดรุ่นนี้แยกกราวด์คอยล์ `RGND` ออกจาก `GND` ฝั่ง LED)*
- **ฝั่งโหลดปั๊มน้ำ:** แหล่งจ่ายไฟ `(+) → COM`, `NO → ปั๊ม (+)` *(เพื่อความปลอดภัยเมื่อไฟดับหรือบอร์ดรีบูต)*

> **หมายเหตุเรื่อง `INVERT_RELAY1_WIRE`:** ใน [`crates/worker/src/handlers.rs`](crates/worker/src/handlers.rs) มีแฟลก `INVERT_RELAY1_WIRE` สำหรับสลับบิต `relay1` ชั่วคราวระหว่างต่อสายทดสอบ สามารถปรับเป็น `false` ได้ทันทีเมื่อต่อขั้ว `COM + NO` และ `RGND` ปกติ

---

## 🚀 การติดตั้ง บิลด์ และ Deploy

### ข้อกำหนดเบื้องต้น
- [Rust Toolchain](https://rustup.rs/) + target `wasm32-unknown-unknown`
- [`wasm-pack`](https://rustwasm.github.io/wasm-pack/) และ `worker-build`
- [Node.js](https://nodejs.org/) (v20+) และ Wrangler (`npm install`)
- [PlatformIO](https://platformio.org/) หรือ Arduino IDE สำหรับแฟลชบอร์ด ESP32

### 1. ตั้งค่า Config & Secrets (ห้าม Commit ขึ้น Git!)
```bash
# สร้างไฟล์ตั้งค่า Cloudflare จาก Template แล้วกรอก GOOGLE_CLIENT_ID, KV ID, D1 ID ของคุณ
cp wrangler.example.jsonc wrangler.jsonc

# สำหรับรัน Local Dev
cp .dev.vars.example .dev.vars

# ตั้งค่า Secret บน Cloudflare Production
npx wrangler secret put DEVICE_TOKEN
```

### 2. รัน Database Migrations (Cloudflare D1)
```bash
npx wrangler d1 migrations apply iot --remote
```

### 3. ทดสอบ (Tests)
```bash
# Unit tests ฝั่ง Rust (shared logic: safety, telemetry, AI parser, insight)
cargo test --workspace

# Contract tests ฝั่ง Firmware
node --test tests/firmware.test.mjs
```

### 4. Build & Deploy ขึ้น Cloudflare
```bash
# 1) Build Frontend WASM -> public/pkg/ (ระบุ URL ของ Worker ที่คุณ deploy)
PSC_API_BASE="https://psc-farm-iot-api.<your-subdomain>.workers.dev" npm run build

# 2) Deploy Backend Worker (Rust -> WASM)
npm run deploy:worker

# 3) Deploy Frontend SPA -> Cloudflare Pages
npm run deploy:pages
```

### 5. อัปโหลดเฟิร์มแวร์ลงบอร์ด ESP32
```bash
# ESP32-S3 (Real Sensors)
cd firmware/esp32s3-real-sensors
pio run -t upload

# ESP32-C6 / ESP32 DevKit (Cloudflare Gateway)
cd ../esp32c6-cloudflare-gateway
cp include/secrets.h.example include/secrets.h
# แก้ไข DEVICE_TOKEN ใน include/secrets.h ให้ตรงกับ Cloudflare Worker Secret
pio run -t upload
```
*(หรือเปิดไฟล์ `.ino` ในโฟลเดอร์ `firmware/arduino/` ด้วย Arduino IDE โดยคัดลอก `secrets.h.example` เป็น `secrets.h` ก่อนอัปโหลด)*

---

## 🔒 ความปลอดภัย

- ห้าม commit ไฟล์ `wrangler.jsonc`, `.dev.vars`, `.env*`, `public/pkg/`, หรือ `**/secrets.h` (ถูกกันไว้ใน `.gitignore` แล้ว)
- ทุก Endpoint ที่แก้ข้อมูลหรือสั่งงานอุปกรณ์ต้องผ่านการตรวจสอบ **Google ID Token (RS256)** และสิทธิ์ **`admin`** ใน D1
- อุปกรณ์ ESP32 ยืนยันตัวตนด้วย Header `X-Device-Token` แบบ constant-time comparison
