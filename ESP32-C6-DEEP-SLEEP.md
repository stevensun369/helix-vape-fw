# ESP32-C6 Deep Sleep Implementation Guide

This document details the technical implementation of the 60-second Deep Sleep timeout for Helix-FW.

## 🔋 Power States
The ESP32-C6 will operate in three primary power modes:
1. **Active Firing:** Full power, CPU @ 160MHz, 100Hz PID loop.
2. **Active Idle:** Screen ON, Sensors @ 0.5Hz, CPU in "Light Sleep" between tasks.
3. **Deep Sleep:** CPU/RAM/Flash/OLED Powered OFF. Only RTC Controller and LP_IO alive.

## ⏱️ Transition Logic
- **Trigger:** 60 seconds of zero activity (no button presses, no firing).
- **Process:**
  1. `power_mgmt_task` detects `Instant::now() - state.last_activity > 60s`.
  2. The task calls `store.save(&config)` to commit settings to NVS Flash.
  3. `state.should_shutdown` is set to `true`.
  4. The Hardware Driver (in `main_esp32c6.rs`) sees the flag and:
     - Turns OFF the OLED (sends `0xAE` display off command).
     - Configures **GPIO5 (Fire)** as an Ext0 wakeup source (Active High).
     - Calls `esp_hal::rtc_cntl::sleep::rtc_sleep`.

## ⚡ Wake-up Sequence (Cold Start)
When the Fire button (GPIO5) is pressed:
1. The RTC controller detects the High level.
2. The chip performs a **Hard Reset**.
3. ROM Bootloader loads the application from SPI Flash (~100ms).
4. `main()` re-initializes I2C and reads settings from Flash.
5. The device starts in `Idle` state and is ready to fire within ~200ms.

## 🛠️ Low-Level Code Example (Production)
```rust
// Configuring GPIO5 as wake-up source
let mut rtc = Rtc::new(peripherals.LPWR);
let wakeup_source = RtioWakeupSource::new(peripherals.GPIO5, WakeupLevel::High);
let sleep_config = RtcSleepConfig::deep();

// Go to sleep
rtc.sleep(&sleep_config, &[&wakeup_source]);
```
