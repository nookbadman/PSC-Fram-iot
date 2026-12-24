# PSC Farm two-board Arduino firmware

## Roles

- `esp32s3-sensor-simulator`: generates sample pH, TDS, air temperature, air humidity, and water temperature values. The same source supports ESP32-S3 and classic ESP32 Dev Module targets, selecting safe UART and relay pins for each.
- `esp32c6-cloudflare-gateway`: receives samples over UART, provisions Wi-Fi with a captive portal, sends telemetry to the Cloudflare Worker over verified HTTPS, and forwards the returned relay targets to the simulator. It supports both ESP32-C6 and classic ESP32 Dev Module targets.

The simulator also sends `water_level_pct: 75` as an internal safety input because the current Cloudflare API blocks pump starts when this value is missing or below its configured minimum. The dashboard does not display this value.

## UART and relay wiring

Use 3.3 V UART logic and connect grounds together:

| Simulator UART | Gateway UART |
| --- | --- |
| ESP32-S3 GPIO17 TX / classic ESP32 GPIO33 TX | ESP32-C6 GPIO16 RX / classic ESP32 GPIO32 RX |
| ESP32-S3 GPIO16 RX / classic ESP32 GPIO32 RX | ESP32-C6 GPIO17 TX / classic ESP32 GPIO33 TX |
| GND | GND |

Relay outputs depend on the simulator chip: ESP32-S3 uses GPIO6 (pump) and GPIO7 (relay 2); classic ESP32 uses GPIO25 and GPIO26. Do not use classic ESP32 GPIO6/7 because those pins connect to SPI flash. The code assumes active-low relay inputs and starts with both relays OFF. Verify trigger polarity and test without mains voltage before connecting a pump.

## Build and flash

Install PlatformIO Core and build each project from its own directory:

```powershell
cd firmware/esp32s3-sensor-simulator
pio run
pio run -t upload

# For a classic ESP32 Dev Module instead of an ESP32-S3:
pio run -e esp32dev
pio run -e esp32dev -t upload

cd ../esp32c6-cloudflare-gateway
# Edit include/secrets.h locally with the device token from Cloudflare.
pio run
pio run -t upload

# For a classic ESP32 Dev Module gateway instead of an ESP32-C6:
pio run -e esp32dev
pio run -e esp32dev -t upload
```

`include/secrets.h` is a local, Git-ignored placeholder in this workspace. Replace its token before flashing; if you recreate the project and that file is missing, copy `include/secrets.h.example` to `include/secrets.h` first. Never paste the token into source code, screenshots, or chat. If a token has already been exposed, rotate the Worker `DEVICE_TOKEN` and update this local file.

The gateway setup access point name and one-time password are printed to its Serial Monitor at 115200 baud. Join that network, then open `http://192.168.4.1` and enter a 2.4 GHz Wi-Fi network. Press `w` in the gateway Serial Monitor to reopen setup later.

The sample device ID defaults to `ESP32S3-NFT-001`; change it in `secrets.h` if the device claim uses another ID. The device token must match the `DEVICE_TOKEN` secret configured on the Cloudflare Worker.

These sketches simulate sensor values; they are for integration testing, not calibrated measurements.
