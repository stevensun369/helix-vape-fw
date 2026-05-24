# helix-fw — firmware baseline

Rust/Embassy firmware for a temperature-controlled vaping device built around the ESP32-C6-MINI-1U. Written to be HAL-agnostic at the logic layer so it can be developed and validated on an STM32U545 Nucleo before the target hardware arrives.

---

## Hardware targets

| Role | Dev board | Production |
|---|---|---|
| MCU | STM32U545 Nucleo | ESP32-C6-MINI-1U |
| HAL crate | `embassy-stm32` | `esp-hal` + `embassy-esp` |

All logic modules are generic over `embedded-hal-async` traits. Only `src/main_stm32.rs` and `src/main_esp32c6.rs` are platform-specific. Build with `--no-default-features --features stm32` during dev.

---

## Crate layout

```
helix-fw/
├── Cargo.toml
├── build.rs                  # linker script selection per feature
├── memory_stm32.x
├── memory_esp32c6.x
└── src/
    ├── main_stm32.rs         # dev entry: init peripherals, spawn tasks
    ├── main_esp32c6.rs       # prod entry: init peripherals, spawn tasks
    ├── types.rs              # all shared data types, no HAL imports
    ├── config.rs             # compile-time constants
    ├── state.rs              # static shared state (Mutex, Signal, Channel)
    ├── persist.rs            # flash save/load of DeviceConfig
    ├── tasks/
    │   ├── mod.rs
    │   ├── fire.rs           # fire button watcher + boot-hold detection
    │   ├── control.rs        # PID / open-loop + DAC writes + safety check
    │   ├── sensing.rs        # ADC owner: mux sequencing, coil probe, readings
    │   ├── display.rs        # OLED render loop
    │   └── input.rs          # -/+/</> debounce, menu state machine
    ├── sensing.rs            # unit conversion, pure functions
    ├── power.rs              # DAC writes (raw I2C), PID step, TCR math
    ├── display.rs            # ssd1306 layout rendering
    └── safety.rs             # stateless safety checks
```

---

## Buttons

| Label | Physical | Idle screen | In menu |
|---|---|---|---|
| `-` | K1 | decrease watts | change value |
| `+` | K2 | increase watts | change value |
| `<` | K3 | — | navigate up / back |
| `>` | K4 (long press) | enter menu | navigate down / select |

- `-`/`+` on the idle screen always adjust watts instantly — even in TC mode, since watts is the most frequently changed value.
- Long press `>` from idle → enter menu.
- Short press `<` from anywhere → go up one level, back to idle at the top.
- Inside a menu item, `-`/`+` change the value; `<`/`>` move between items.
- Fire button is a dedicated fifth input, separate from the four navigation buttons.

---

## Operating modes

Mode is determined by the selected coil material. There is no separate mode toggle.

| Material setting | Mode | Control strategy |
|---|---|---|
| Off | Wattage | Open-loop: user sets watts, firmware holds calculated voltage |
| SS316L | TC | Closed-loop PID targeting temperature, capped at user watt limit |
| Ni200 | TC | Same |
| Titanium | TC | Same |

In TC mode the control loop respects **both** a temperature ceiling and a watt ceiling. Whichever limit would be exceeded first determines the DAC output — effectively `output = min(pid_output, watts_to_dac(max_watts))`.

---

## Shared data types (`types.rs`)

```rust
/// Coil material — Off means wattage mode, any other value enables TC
/// with the corresponding TCR coefficient.
#[derive(Clone, Copy, PartialEq, defmt::Format)]
pub enum CoilMaterial {
    Off,        // wattage mode
    SS316L,
    Ni200,
    Titanium,
}

impl CoilMaterial {
    pub fn is_tc(&self) -> bool { *self != CoilMaterial::Off }

    pub fn tcr_ppm(&self) -> f32 {
        match self {
            Self::SS316L   => crate::config::TCR_SS316L,
            Self::Ni200    => crate::config::TCR_NI200,
            Self::Titanium => crate::config::TCR_TITANIUM,
            Self::Off      => 0.0,
        }
    }
}

/// Latest readings from the ADC — updated by sensing_task every poll cycle.
/// All derived values (resistance, temp, power) computed here too.
#[derive(Clone, Copy, Default, defmt::Format)]
pub struct SensorReadings {
    pub current_a: f32,
    pub vout_v: f32,
    pub vbat_v: f32,
    pub coil_resistance_ohm: f32,   // vout / current (guarded against div/0)
    pub coil_temp_c: f32,           // from TCR; 0.0 in wattage mode
    pub power_w: f32,               // vout * current
}

/// Persisted user configuration — saved to flash on change, loaded on boot.
#[derive(Clone, defmt::Format)]
pub struct DeviceConfig {
    pub material: CoilMaterial,
    pub target_watts: f32,          // used in both modes
    pub max_watts_tc: f32,          // TC mode watt ceiling (independent of target_watts)
    pub target_temp_c: f32,         // TC mode temperature target
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self {
            material: CoilMaterial::Off,
            target_watts: 10.0,
            max_watts_tc: 37.0,
            target_temp_c: 200.0,
        }
    }
}

/// Full runtime device state — lives inside the shared Mutex.
/// DeviceConfig fields are mirrored here after load/change.
#[derive(Clone)]
pub struct DeviceState {
    pub config: DeviceConfig,
    pub r_cold_ohm: f32,            // 0.0 = no valid reading
    pub readings: SensorReadings,
    pub is_firing: bool,
    pub fault: Option<SafetyFault>,
    pub ui: UiState,
}

#[derive(Clone, Copy, PartialEq, defmt::Format)]
pub enum SafetyFault {
    BatteryLow,
    Timeout,
    /// R < SHORT_CIRCUIT_OHM — shorted leads or coil with no cotton
    ShortCircuit,
    /// R > NO_COIL_OHM or no ADC response — no coil attached
    NoCoil,
}

/// Menu state machine state — owned inside DeviceState so display_task
/// can render correctly without extra shared state.
#[derive(Clone, PartialEq)]
pub enum UiState {
    Idle,
    Measuring,                      // brief "MEASURING..." screen during coil probe
    Menu(MenuItem),
}

#[derive(Clone, PartialEq)]
pub enum MenuItem {
    WattControl,
    MaterialSelect,                 // Off / SS316L / Ni200 / Ti — also enables TC
    TcTemp,                         // only shown if material != Off
    TcMaxWatts,                     // only shown if material != Off
    ChangeCoil,
}
```

---

## Compile-time constants (`config.rs`)

```rust
// ── Battery ────────────────────────────────────────────────────────────────
pub const VBAT_CUTOFF_V: f32         = 3.4;
pub const VBAT_MAX_V: f32            = 4.2;

// ── Output limits ──────────────────────────────────────────────────────────
pub const VOUT_MIN_V: f32            = 1.0;
pub const VOUT_MAX_V: f32            = 10.0;
pub const POWER_MAX_W: f32           = 80.0;    // absolute hardware ceiling
pub const WATTS_STEP: f32            = 0.5;     // -/+ increment on idle screen

// ── DAC / LM5175 FB pin ────────────────────────────────────────────────────
// Linear mapping: 0.2 V FB → 1 V out, 3.1 V FB → 10 V out
pub const DAC_FB_MIN_V: f32          = 0.2;
pub const DAC_FB_MAX_V: f32          = 3.0;     // firmware clamp below 3.1 V HW max
pub const DAC_BITS: u16              = 4096;    // MCP4725 12-bit
pub const DAC_VCC: f32               = 3.3;
// MCP4725 I2C fast-write: 2 bytes [code >> 4, (code & 0x0F) << 4]
// No external crate used — raw I2C writes in power.rs

// ── Safety ─────────────────────────────────────────────────────────────────
pub const MAX_FIRE_MS: u64           = 10_000;
/// Below this → shorted leads or no cotton
pub const SHORT_CIRCUIT_OHM: f32     = 0.05;
/// Above this → no coil attached
pub const NO_COIL_OHM: f32           = 3.0;

// ── Sensing ────────────────────────────────────────────────────────────────
pub const SHUNT_OHM: f32             = 0.002;   // 2 mΩ shunt resistor
pub const VOUT_DIVIDER_RATIO: f32    = 0.1;     // resistor divider on V_out
pub const SENSING_PERIOD_MS: u64     = 50;      // 20 Hz ADC poll while firing
pub const COIL_DETECT_PERIOD_MS: u64 = 2_000;  // idle coil probe interval
pub const PROBE_DAC_CODE: u16        = 100;     // minimal DAC output during probe pulse
pub const PROBE_PULSE_MS: u64        = 100;     // probe pulse duration

// ── TCR (ppm/°C) ───────────────────────────────────────────────────────────
pub const TCR_SS316L: f32            = 880.0;
pub const TCR_NI200: f32             = 5_000.0;
pub const TCR_TITANIUM: f32          = 3_500.0;
pub const AMBIENT_TEMP_C: f32        = 25.0;

// ── PID (TC mode) ──────────────────────────────────────────────────────────
// Per-material starting points — tune on real hardware
pub const PID_KP_SS316L: f32         = 0.05;
pub const PID_KI_SS316L: f32         = 0.01;
pub const PID_KD_SS316L: f32         = 0.001;
pub const PID_KP_NI200: f32          = 0.02;
pub const PID_KI_NI200: f32          = 0.005;
pub const PID_KD_NI200: f32          = 0.0005;
pub const PID_KP_TI: f32             = 0.03;
pub const PID_KI_TI: f32             = 0.008;
pub const PID_KD_TI: f32             = 0.0008;

// ── I2C addresses ──────────────────────────────────────────────────────────
pub const I2C_ADDR_ADS1015: u8       = 0x48;   // ADDR → GND
pub const I2C_ADDR_MCP4725: u8       = 0x60;   // A0 → GND
pub const I2C_ADDR_SSD1306: u8       = 0x3C;
pub const I2C_FREQ_HZ: u32           = 400_000;

// ── Display ────────────────────────────────────────────────────────────────
pub const DISPLAY_REFRESH_MS: u64    = 100;    // 10 Hz
// Canvas: 128 × 64 px. Layout calibrated visually — see display.rs.

// ── Button timing ──────────────────────────────────────────────────────────
pub const DEBOUNCE_MS: u64           = 20;
pub const LONG_PRESS_MS: u64         = 600;
pub const HOLD_COIL_WIPE_MS: u64     = 1_500;  // hold -/+ on ChangeCoil to wipe

// ── Boot ───────────────────────────────────────────────────────────────────
pub const BOOT_PROBE_DELAY_MS: u64   = 500;    // first coil probe after power-on
```

---

## Shared state (`state.rs`)

```rust
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex, signal::Signal};
use crate::types::DeviceState;

/// Primary device state. All tasks read/write through this.
pub static DEVICE_STATE: Mutex<CriticalSectionRawMutex, DeviceState> =
    Mutex::new(DeviceState::boot_default());

/// Set true while fire button is physically held. Watched by control_task.
pub static FIRE_HELD: Signal<CriticalSectionRawMutex, bool> = Signal::new();

/// Signals sensing_task to run an immediate coil probe (used after coil wipe
/// and on boot). sensing_task sets this back to false when done.
pub static PROBE_REQUEST: Signal<CriticalSectionRawMutex, bool> = Signal::new();
```

`DeviceState::boot_default()` initialises with `fault: Some(NoCoil)`, `r_cold_ohm: 0.0`, `ui: UiState::Idle`. The device is effectively locked until the first probe clears the fault.

---

## I2C bus sharing

All three I2C devices (ADS1015, MCP4725, SSD1306) share one bus. The correct Embassy pattern:

```rust
// in main_*.rs
use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::mutex::Mutex;

let i2c_bus: Mutex<NoopRawMutex, _> = Mutex::new(i2c_peripheral);

// Each task gets its own I2cDevice — cheaply cloneable handles to the shared bus
let i2c_for_adc  = I2cDevice::new(&i2c_bus);
let i2c_for_dac  = I2cDevice::new(&i2c_bus);
let i2c_for_oled = I2cDevice::new(&i2c_bus);
```

`I2cDevice` serialises access under a mutex internally — no manual locking needed in tasks.

> **Note on `ads1x1x`:** the crate currently targets `embedded-hal 0.2`, not 1.0. Bridge with `embedded-hal-compat` (`.forward()` adapter) or write a thin wrapper. The ADS1015 protocol is simple enough that a direct wrapper over raw I2C is a viable alternative.

> **Note on MCP4725 DAC:** no suitable async Rust crate exists. Use raw I2C writes directly in `power.rs`. Fast-write command: 2 bytes `[(code >> 4) as u8, ((code & 0x0F) << 4) as u8]` sent to `I2C_ADDR_MCP4725`.

---

## ADC ownership and mux sequencing

`sensing_task` **exclusively owns** the ADS1015. No other task touches it. This is intentional — the ADS1015 has a single internal mux that must be switched between reads, and serialising all reads in one task avoids any coordination overhead.

Read sequence per cycle (one-shot mode, switch mux between each):
1. Differential A0–A1 → shunt current
2. Single-ended A2 → V_out (via resistor divider)
3. Single-ended A3 → V_bat

`safety::probe_coil()` is called directly from inside `sensing_task` (not from a separate task), so it naturally has exclusive ADC access. It sets DAC to `PROBE_DAC_CODE`, waits `PROBE_PULSE_MS`, reads differential A0–A1, then sets DAC back to 0.

---

## Task responsibilities

### `sensing_task`
Owns: ADS1015 driver.

**While firing** (polls at `SENSING_PERIOD_MS`):
- Run mux sequence → compute `SensorReadings` via `sensing::convert()`
- If TC mode: compute `coil_temp_c` via `power::estimate_temp()`
- Lock `DEVICE_STATE`, write `readings`, unlock

**While idle** (polls at `COIL_DETECT_PERIOD_MS`):
- Run `safety::probe_coil()` (or immediately if `PROBE_REQUEST` is set)
- Evaluate result:
  - `SHORT_CIRCUIT_OHM < R < NO_COIL_OHM` → store `r_cold_ohm`, clear fault
  - `R < SHORT_CIRCUIT_OHM` → set `fault = Some(ShortCircuit)`, clear `r_cold_ohm`
  - `R > NO_COIL_OHM` → set `fault = Some(NoCoil)`, clear `r_cold_ohm`

### `control_task`
Owns: MCP4725 (raw I2C handle).
Also owns: `PidState` (lives as a local variable inside this task, reset on each fire event).

Watches `FIRE_HELD`:
- **On true** (fire starts):
  - Check `DEVICE_STATE.fault` — if set, ignore (fire_task already swallows the button, but double-check)
  - Wattage mode: compute `power::watts_to_dac_code(target_watts, r_cold_ohm)` once, write DAC, hold
  - TC mode: loop at `SENSING_PERIOD_MS`:
    - Read `readings` from state
    - `pid_output = power::pid_step(target_temp_c, coil_temp_c, material, &mut pid_state)`
    - `watts_ceiling = power::watts_to_dac_code(max_watts_tc, r_cold_ohm)`
    - `dac_code = pid_output.min(watts_ceiling)`
    - Write DAC
    - Run `safety::check()` — on fault: write fault to state, set DAC to 0, break
- **On false** (fire ends):
  - Set DAC to 0, reset `PidState`
  - If `DeviceConfig` in RAM differs from last saved config → write to flash
  - This is the only place flash writes happen. Changes made in menus but never
    fired are intentionally discarded on power loss.

### `fire_task`
Owns: fire button GPIO.

- `wait_for_any_edge()` loop
- On press:
  - If `DEVICE_STATE.fault.is_some()` → swallow silently, no output
  - Else → set `FIRE_HELD` signal true, record `fire_start`
- On release → set `FIRE_HELD` false
- **Boot-hold detection**: on boot, if fire button is already held when the task starts, arm a flag. As soon as the first probe clears the fault, immediately set `FIRE_HELD` true without waiting for an edge. This makes wake-from-sleep + fire as fast as possible.

### `display_task`
Owns: SSD1306 driver.

Runs every `DISPLAY_REFRESH_MS`. Reads `DEVICE_STATE` (non-blocking lock attempt — skip frame if busy). Calls `display::render()`.

**Main screen layout (128×64 px):**
```
┌─────────────────────────────┐
│ [mode]              [bat%]  │  ← row 0, small font
│                             │
│        XX.X W               │  ← centre, large font (primary value)
│                             │
│  XXX°C          X.XXΩ       │  ← bottom row, small font
└─────────────────────────────┘
```
Mode indicator: `W` for wattage, material name (`SS` / `Ni` / `Ti`) for TC.
Fault overlays: `NO COIL` or `SHORT` replace the wattage when fault is active.
`MEASURING...` shown during coil probe.

> Display font sizes and exact pixel coordinates are left to be tuned on real hardware. The layout above is a target, not hardcoded positions.

### `input_task`
Owns: four button GPIOs (-/+/</>).

Runs debounce (`DEBOUNCE_MS`) on all four. Detects short press, long press (`LONG_PRESS_MS`), and hold (`HOLD_COIL_WIPE_MS` for coil wipe).

**Menu state machine:**

```
Idle
 ├─ -/+            → adjust target_watts by WATTS_STEP (clamped to POWER_MAX_W)
 │                   update RAM only — flash written on fire end
 └─ long press >   → Menu(WattControl)

Menu(item)
 ├─ <              → previous item (or back to Idle if at first)
 ├─ >              → next item (skip TcTemp/TcMaxWatts if material == Off)
 ├─ -/+            → change value of current item (described below)
 └─ (timeout 30s)  → back to Idle without saving (for non-destructive exit)

  WattControl     : -/+ change target_watts
  MaterialSelect  : -/+ cycle Off -> SS316L -> Ni200 -> Titanium -> Off
                    switching to Off resets PidState on next fire
  TcTemp          : -/+ change target_temp_c (shown only if material != Off)
  TcMaxWatts      : -/+ change max_watts_tc (shown only if material != Off)
  ChangeCoil      : hold - or + for HOLD_COIL_WIPE_MS
                    -> clear r_cold_ohm
                    -> set PROBE_REQUEST
                    -> set ui = UiState::Measuring
                    -> back to Idle after probe completes

All changes update DeviceState in RAM only. Nothing is written to flash here.
Config is committed to flash only on fire event end — see control_task.
```

---

## Module interfaces

### `sensing.rs`
```rust
/// Convert raw ADS1015 counts to physical SensorReadings.
/// Pure — no async, no HAL, unit-testable on host.
pub fn convert(
    shunt_raw: i16,
    vout_raw: i16,
    vbat_raw: i16,
    adc_fsr_v: f32,
) -> SensorReadings
```

### `power.rs`
```rust
/// Estimate coil temperature from current and cold resistance.
/// T = T_ambient + (R - R_cold) / (R_cold × TCR_ppm × 1e-6)
pub fn estimate_temp(r_ohm: f32, r_cold_ohm: f32, tcr_ppm: f32) -> f32

/// Open-loop wattage mode: compute DAC code for a target watt output.
/// V_target = sqrt(P × R_coil), mapped to FB voltage, clamped to DAC range.
/// Uses r_cold_ohm as the resistance estimate (fixed, no thermal correction).
pub fn watts_to_dac_code(target_w: f32, r_cold_ohm: f32) -> u16

/// TC mode PID step. Returns DAC code. Call at SENSING_PERIOD_MS rate.
/// PidState must be reset (Default::default()) at the start of each fire event.
pub fn pid_step(
    setpoint_c: f32,
    measured_c: f32,
    material: CoilMaterial,
    state: &mut PidState,
) -> u16

/// Convert a target FB voltage to a 12-bit MCP4725 DAC code.
/// Clamps to [DAC_FB_MIN_V, DAC_FB_MAX_V].
pub fn v_fb_to_dac_code(v_fb: f32) -> u16

/// Write a DAC code to MCP4725 via raw I2C fast-write (2 bytes).
/// Call with the I2cDevice handle owned by control_task.
pub async fn dac_write<I: I2c>(i2c: &mut I, code: u16) -> Result<(), I::Error>
```

### `display.rs`
```rust
/// Render the current state onto the display.
/// Called by display_task with the driver it owns.
pub fn render<D: DrawTarget<Color = BinaryColor>>(
    target: &mut D,
    state: &DeviceState,
)
```

### `safety.rs`
```rust
/// Stateless check during firing. Returns Some(fault) if any limit breached.
/// - BatteryLow   : vbat_v < VBAT_CUTOFF_V
/// - Timeout      : now - fire_started_at > MAX_FIRE_MS
/// - ShortCircuit : coil_resistance_ohm < SHORT_CIRCUIT_OHM
/// - NoCoil       : coil_resistance_ohm > NO_COIL_OHM
pub fn check(readings: &SensorReadings, fire_started_at: Instant) -> Option<SafetyFault>

/// Run a coil probe from inside sensing_task.
/// Sets DAC to PROBE_DAC_CODE, waits PROBE_PULSE_MS, reads resistance, sets DAC to 0.
/// Returns None if reading is out of valid range.
pub async fn probe_coil<I: I2c, A: AdcDevice>(
    i2c: &mut I,
    adc: &mut A,
) -> Option<f32>
```

---

## Persistent storage (`persist.rs`)

`DeviceConfig` (material, target_watts, max_watts_tc, target_temp_c) is saved to flash and reloaded on every boot.

On STM32: use `embassy-stm32` flash API.
On ESP32-C6: use `esp-storage` crate (NVS partition).

Abstract behind a trait so `main_*.rs` injects the right implementation:

```rust
pub trait ConfigStore {
    async fn load(&mut self) -> DeviceConfig;
    async fn save(&mut self, config: &DeviceConfig);
}
```

`r_cold_ohm` is **never persisted** — always re-probed on boot.
`SafetyFault` is **never persisted** — always starts as `Some(NoCoil)` until first probe.

---

## Boot sequence

```
Power on / wake from deep sleep
  │
  ├─ Load DeviceConfig from flash → populate DeviceState
  │   (if flash empty/corrupt → use DeviceConfig::default())
  │
  ├─ Start all tasks
  │   DeviceState.fault = Some(NoCoil)   ← device locked at this point
  │   Display shows main screen with NO COIL overlay
  │
  ├─ fire_task: check if fire button already held → arm boot-hold flag
  │
  ├─ After BOOT_PROBE_DELAY_MS (500ms):
  │   sensing_task runs first coil probe
  │   ├─ Coil found → clear fault, store r_cold_ohm
  │   │   └─ if boot-hold flag set → immediately set FIRE_HELD = true → fire
  │   └─ No coil / short → fault remains, display updates, fire stays blocked
  │
  └─ Normal operation
```

Deep sleep is ESP32-C6 only (not implemented on STM32 dev target — stub with a no-op behind a feature flag). Any button press or fire button press triggers wake. RAM is lost on deep sleep; boot sequence above always runs in full on wake.

---

## Key crate dependencies

```toml
[dependencies]
embassy-executor     = { version = "0.6", features = ["task-arena-size-65536"] }
embassy-time         = { version = "0.3" }
embassy-sync         = { version = "0.6" }
embassy-embedded-hal = { version = "0.2" }   # I2cDevice shared bus
embedded-hal         = { version = "1.0" }
embedded-hal-async   = { version = "1.0" }
embedded-hal-compat  = { version = "0.8" }   # bridge ads1x1x (eh 0.2) to eh 1.0
embedded-graphics    = { version = "0.8" }
ssd1306              = { version = "0.9" }
ads1x1x              = { version = "0.2" }   # eh 0.2 — use compat shim
pid                  = { version = "4.0" }
heapless             = { version = "0.8" }
defmt                = { version = "0.3" }
defmt-rtt            = { version = "0.4" }
panic-probe           = { version = "0.3" }

[features]
default = ["stm32"]

[target.'cfg(feature = "stm32")'.dependencies]
embassy-stm32 = { version = "0.1", features = [
    "stm32u545re", "time-driver-any", "unstable-pac", "exti"
] }

[target.'cfg(feature = "esp32c6")'.dependencies]
esp-hal         = { version = "0.18", features = ["esp32c6", "async"] }
esp-hal-embassy = { version = "0.1", features = ["esp32c6"] }
esp-storage     = { version = "0.3" }        # NVS flash for DeviceConfig
```

> **task-arena-size:** start at 65536 bytes and reduce if you run out of flash. If tasks fail to spawn with no useful error message, this is the first thing to check.

---

## Open questions / deferred

- **Display pixel coordinates:** left to be tuned visually on real hardware. The layout description in `display_task` is a target, not hardcoded values.
- **Battery % curve:** start with linear map (3.4–4.2 V → 0–100%). Replace with 18650 discharge lookup table if accuracy matters.
- **PID anti-windup:** configure `pid` crate output limits to `DAC_BITS - 1`. Integral term should also be clamped to prevent windup during the period where output is being limited by the watt ceiling.
- **Wattage mode R estimate:** `watts_to_dac_code` uses `r_cold_ohm` as a fixed resistance. In wattage mode, actual resistance drifts with temperature. This is a known simplification — document it clearly in `power.rs`.
- **Config save strategy:** flash is written only on fire event end, never from the menu directly. Changes that are never fired are intentionally lost on power loss — this avoids flash wear from button exploration and matches natural usage patterns.
- **ads1x1x one-shot vs continuous:** use one-shot mode (lower power, explicit per-channel trigger). Each channel read takes ~1 ms at 1600 SPS; three sequential reads add ~3 ms per sensing cycle, well within the 50 ms budget.
