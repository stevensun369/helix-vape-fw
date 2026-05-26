# Helix-FW Architecture

High-performance, safety-critical firmware for the ESP32-C6 (Production) and STM32 (Validation). Built with a **Total Logical Decoupling** architecture.

## 🧠 System Philosophy: Brain vs. Nervous System
Helix-FW is designed around the principle of logical purity. We separate the "thinking" (formulas, safety rules, UI states) from the "doing" (toggling pins, I2C timing).

*   **The Brain (`src/`):** Pure, procedural functions that are HAL-agnostic. These handle 100% of the mathematical and decision-making logic.
*   **The Nervous System (`src/tasks/`):** Thin, asynchronous drivers that manage hardware orchestration. They don't make decisions; they simply call "Brain" functions and act on the results.

### Why this matters:
-   **100% Host-Testable:** All safety and UI logic can be verified on a PC without physical hardware.
-   **Cross-Platform:** The core logic is identical whether running on an ESP32 or an STM32.
-   **Deterministic Safety:** Hardware interrupts and race conditions are mitigated by centralizing state transitions in a single logic engine.

## 🏗️ Technical Map
```mermaid
graph TD
    subgraph "Nervous System (src/tasks/)"
        T_FIRE[fire_task]
        T_SENSE[sensing_task]
        T_INPUT[input_task]
        T_CTRL[control_task]
        T_PWR[power_mgmt_task]
    end

    subgraph "Logical Core (src/)"
        B_INPUT[input.rs Brain]
        B_SENSE[sensing.rs Processor]
        B_PWR[power.rs Decision Engine]
        B_STATE[state.rs Mutex]
    end

    T_INPUT -- "evaluate_buttons()" --> B_INPUT
    T_FIRE -- "is_firing = true/false" --> B_STATE
    T_SENSE -- "is_probing = true/false" --> B_STATE
    T_SENSE -- "handle_probe_result()" --> B_SENSE
    T_CTRL -- "Monitors is_firing / is_probing" --> B_STATE
    T_CTRL -- "pid_step() / finalize_puff()" --> B_PWR
    T_PWR -- "evaluate_power_state()" --> B_PWR

    B_INPUT -- "transition()" --> B_STATE
    B_SENSE -- "process_firing_readings()" --> B_STATE
```

## 🛡️ Security & Safety Measures
The firmware implements multiple layers of protection to ensure battery and user safety:

1.  **Inverse DAC Scaling:** Mathematically mapped to the TI PMP20410 feedback injection circuit. Higher DAC voltage results in lower output, ensuring the regulator never defaults to maximum power on a logical error. Safe idle is ~1.0V (DAC 3723).
2.  **State-Driven Synchronization:** Firing and probing use a shared-state handshake. The `control_task` only enables the `EN` pin when `is_firing` or `is_probing` is set and verified against safety faults.
3.  **Strict State Lockouts:** Firing is physically blocked by the logic layer if the UI is in `Locked`, `Measuring`, `NoCoil`, or `NewCoil` states.
4.  **The "Sequence of Truth":** Resistance calibration (`r_cold_ohm`) is a synchronous handshake. The system stays in a `Measuring` state for 200ms and only transitions to `Idle` after a valid probe is confirmed in RAM.
5.  **Probe Handshake:** Idle resistance checks (`probe_coil`) briefly signal the `control_task` to enable the `EN` pin, ensuring accurate readings while maintaining the `EN` pin's exclusive ownership by the control task.
6.  **Smart Fault Filtering:** Battery low faults require 3 consecutive samples (150ms) to trigger a shutdown, preventing "jittery" resets during high-current voltage sag.
7.  **PID Anti-Windup:** The control loop prevents integral windup at both the power ceiling and the 0V floor, ensuring rapid response and zero overshoot.

## 💾 Memory & Persistence
Helix-FW uses a high-reliability storage engine to ensure user settings survive power loss and deep sleep.

### Sequential Storage (Wear Leveling)
Instead of overwriting the same flash address every time (which kills the hardware), we use **sequential-storage**. New settings are appended to a log. The system only performs a slow "erase" cycle when a full 4KB sector is exhausted.

### Binary Serialization (Postcard)
We use the **Postcard** format (via `Serde`) to serialize the `DeviceConfig` struct. This is a compact, type-safe binary format that is significantly more efficient than JSON or raw C-struct casting.

```mermaid
graph LR
    subgraph "RAM State"
        A[DeviceConfig Struct]
    end
    subgraph "Brain (src/persist.rs)"
        B[Postcard Serializer]
    end
    subgraph "Flash Hardware"
        C[Sector 1: 0x200000]
        D[Sector 2: 0x201000]
    end

    A -->|1. Dirty Bit Set| B
    B -->|2. Binary Blob| C
    C -->|3. Append to Log| C
    C -->|4. If Full, Rotate to| D
    D -->|5. Erase Old Sector| C
```

## 🕹️ Interaction Flow
How a physical interaction becomes a system action.

```mermaid
sequenceDiagram
    participant P as Physical Button (K1-K4)
    participant T as input_task (Driver)
    participant B as input.rs (Brain)
    participant S as DEVICE_STATE (RAM)

    P->>T: Voltage High
    T->>B: evaluate_buttons(m, p, b, s, now)
    B-->>T: Some(UserEvent::SelectLong)
    T->>B: transition(CurrentState, SelectLong, config)
    B-->>T: NewState(MenuItem::MaterialSelect)
    T->>S: Update UI State & Set Dirty Bit
```

## 🔋 Power Management
### 60-Second Deep Sleep
The device enters a zero-power Deep Sleep state after 60 seconds of inactivity.
1.  **Auto-Save:** Settings (Watts/Material) are committed to SPI Flash before shutdown via `power_mgmt_task`.
2.  **OLED Power Down:** Explicit `0xAE` command is sent to pixels to prevent burn-in.
3.  **RTC Wakeup:** GPIO5 (Fire Button) is configured as a wake-up source.
4.  **Cold Start:** Wake-up triggers a hard reset, loading saved settings from Flash in ~150ms.

## 🧪 Testing Philosophy
We use **Test-Driven Development (TDD)**. All logical blocks have matching unit tests that run on the host target (`x86_64`).

### How to Run Tests:
```bash
./test.sh
```
This script executes **34 exhaustive logic tests**, verifying:
-   **Flash Hardening:** A 300-cycle "Torture Test" verifying data survival across multiple sector rotations and erasures.
-   **Persistence:** Wear-leveling, binary save/load, and config integrity.
-   **Hierarchical Navigation:** Backward navigation and "Wizard" flow.
-   **Physics:** TCR temperature estimation and PID anti-windup logic.
-   **Interrupts:** Handling coil removal during active measurements or menu navigation.

## 🛠️ Hardware Specification (ESP32-C6)
-   **Regulator:** LM5175 Buck-Boost (1.0V - 10.0V @ 80W).
-   **ADC:** ADS1015 (12-bit, Differential Current Sensing, Single-ended Vout/Vbat).
-   **DAC:** MCP4726 (12-bit, Fast Write Protocol).
-   **I2C:** Shared bus @ 400kHz.
-   **Flash:** Internal SPI Flash (Sequential Storage Partition starting @ 2MB).
-   **Pins:** GPIO4 (EN), GPIO5 (Fire), GPIO0-3 (K1-K4), GPIO6/7 (I2C).

## 🧩 Engineering Notes (2026-05-26)
The control loop now signals desired DAC codes to a central **I2C arbiter** task, which owns the bus and applies the latest DAC value with priority. Sensing and OLED shutdown are also routed through this arbiter to keep I2C latency predictable under contention.

Deep sleep now uses a request/complete handshake between `power_mgmt_task` and the ESP32 shutdown task, so the system only considers shutdown handled once the sequence begins.
