# helix-fw — Project Specification v1.0

## 📘 Overview
Rust/Embassy firmware for a high-performance temperature-controlled vaping device. Optimized for the **ESP32-C6** (Production) and **STM32U545** (Validation).

## 🛠️ Hardware Stack
- **MCU:** ESP32-C6-MINI-1U
- **Regulator:** LM5175 (Buck-Boost)
- **DAC:** MCP4726 (12-bit, 3-byte I2C protocol)
- **ADC:** ADS1015 (12-bit, 3300 SPS)
- **Display:** SSD1306 (128x64 OLED, I2C)
- **Pins:**
  - `GPIO4`: LM5175 EN (Active High - Physical Master Interlock)
  - `GPIO5`: Fire Button (Active High)
  - `GPIO0-3`: UI Buttons (K1-K4)
  - `GPIO6/7`: I2C SDA/SCL (400kHz, 4.7k Pull-ups)

## 🧮 Physical Constants & Math
### 1. Resistor Dividers
- **Battery (Vbat):** 100k Top / 200k Bottom (Ratio 0.666). Floor: 3.4V.
- **Output (Vout):** 120k Top / 47k Bottom (Ratio 0.281). Ceiling: 10.0V.
- **Shunt:** 10mOhm (Current sensing).

### 2. Control Logic
- **DAC Injection:** 0.2V DAC -> 1.0V Out | 3.0V DAC -> 10.0V Out (Safety margin below 3.1V physical limit).
- **TCR Formula:** `T = T_amb + (R - R_cold) / (R_cold * TCR)`.
- **PID Loop:** 100Hz frequency, material-specific coefficients for SS316L, Ni200, Ti.

## 🕹️ Interaction Model (K1–K4)
- **K1 (-)** / **K2 (+)**: Decrement/Increment values. "NO" on prompts.
- **K3 (<)**: Escape/Back. "YES" on prompts.
- **K4 (>)**: 
  - Short Click: Next menu item. "YES" on prompts.
  - Long Press (600ms): Enter settings menu from Idle.
- **5-Click Pattern:** Clicking the Fire button 5 times within 2 seconds toggles the `Locked` state.

## 🛡️ Safety & UI Logic
1. **Pocket Lock:** EN pin is physically locked out while in `is_locked` state.
2. **Voltage Sag:** Battery faults require 3 consecutive low readings (150ms) to trigger shutdown.
3. **New Coil Prompt:** If a coil is detected after a `NoCoil` state, display "NEW COIL? [NO] [YES]".
4. **Puff Stats:** Post-puff summary (Duration, Energy/Temp) displayed for 2 seconds.
5. **Full-Screen Faults:** Big text alerts for `LOW BATTERY`, `SHORTED`, etc.

## 🔋 Power Management: Deep Sleep
- **Inactivity Timeout:** 60 seconds of zero button/fire activity.
- **Sleep Mode:** Deep Sleep (CPU/RAM/Flash OFF). RTC controller active.
- **Wake-up Source:** GPIO5 (Fire Button) triggers a full chip reset.
- **Smart Persistence:** Settings are committed to NVS (Flash) at the **end of a puff**, and only if a "Dirty Bit" is set (i.e., the user changed a setting in the UI). This drastically reduces flash wear.

## ⚡ Performance: Firing Latency Comparison

### Scenario A: Warm Start (Active Idle)
*Total Time: ~21ms to 26ms*
- Debounce: 20ms
- Safety Interlock: <1ms
- Task Wake: <1ms
- Bus/DAC Command: ~4ms

### Scenario B: Cold Start (From Deep Sleep)
*Total Time: ~150ms to 250ms*
- Bootloader/Verification: ~100ms
- HW Init (Clocks/I2C): ~30ms
- App Logic & Task Spawning: ~20ms
- *Note: This only happens on the first puff after the 60s timeout.*

## 🏗️ Software Architecture
- **Global State:** Mutex-protected `DEVICE_STATE` in RAM.
- **Async Mutex:** Shared I2C bus with non-blocking priority queuing.
- **TDD Requirement:** All new features must have hardened tests written *before* implementation.
- **Logging:** Switchable `defmt` (HW) and `log` (Host) via `LOGGING_ENABLED` constant.
