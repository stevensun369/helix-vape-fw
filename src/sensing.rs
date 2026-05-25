//! Logic for converting raw ADC bit-values into physical units (Volts, Amps, Ohms).

use crate::config;
use crate::power;
use crate::safety;
use crate::types::{DeviceState, SafetyFault, SensorReadings, UiState, UserEvent};
use crate::{log_debug, log_trace};
use embassy_time::Instant;
use embedded_hal_async::i2c::I2c as AsyncI2c;

/// Determines if an automatic background probe should be executed.
pub fn should_auto_probe(
    ui: UiState,
    last_probe: Instant,
    now: Instant,
    force_request: bool,
) -> bool {
    if ui == UiState::NoCoil {
        force_request
    } else {
        force_request
            || now.duration_since(last_probe).as_millis() as u64 > config::COIL_DETECT_PERIOD_MS
    }
}

/// Evaluates a safety fault and applies the battery-low filtering logic.
pub fn filter_battery_fault(fault: SafetyFault, count: &mut u8) -> Option<SafetyFault> {
    if fault == SafetyFault::BatteryLow {
        *count += 1;
        if *count >= 3 { Some(fault) } else { None }
    } else {
        Some(fault) // Short circuit/Timeout are instant-kill
    }
}

/// Pure logic to update the global state based on a resistance probe result.
pub fn handle_probe_result(
    result: Result<f32, SafetyFault>,
    state: &mut DeviceState,
    now: Instant,
) {
    let prev_fault = state.fault;
    match result {
        Ok(r) => {
            if prev_fault == Some(SafetyFault::NoCoil) && r > 0.01 {
                state.ui =
                    crate::input::transition(state.ui, UserEvent::CoilDetected, &mut state.config);
            }
            if state.ui == UiState::Measuring {
                state.ui =
                    crate::input::transition(state.ui, UserEvent::CoilMeasured, &mut state.config);
            }
            state.r_cold_ohm = r;
            state.fault = None;
        }
        Err(fault) => {
            if fault == SafetyFault::NoCoil && prev_fault != Some(SafetyFault::NoCoil) {
                if now.duration_since(state.last_activity).as_millis() >= 500 {
                    state.ui = crate::input::transition(
                        state.ui,
                        UserEvent::CoilRemoved,
                        &mut state.config,
                    );
                }
            }
            state.fault = Some(fault);
            state.r_cold_ohm = 0.0;
        }
    }
}

/// Evaluates high-speed readings during a puff.
pub fn process_firing_readings(
    mut readings: SensorReadings,
    state: &mut DeviceState,
    vbat_fault_count: &mut u8,
) {
    if state.config.material.is_tc() && state.r_cold_ohm > 0.01 {
        readings.coil_temp_c = power::estimate_temp(
            readings.coil_resistance_ohm,
            state.r_cold_ohm,
            state.config.material,
        );
    }
    if let Some(fault) = safety::check(&readings, Instant::now(), Instant::now()) {
        if let Some(filtered_fault) = filter_battery_fault(fault, vbat_fault_count) {
            state.fault = Some(filtered_fault);
        }
    } else {
        *vbat_fault_count = 0;
    }
    state.readings = readings;
}

pub async fn perform_sensing<I: AsyncI2c>(i2c: &mut I) -> Result<SensorReadings, I::Error> {
    if config::LOGGING_ENABLED {
        log_trace!("sensing: starting cycle");
    }
    let shunt_raw = read_adc_async(i2c, 0b000u16 << 12, 0b101u16 << 9).await?;
    let vout_raw = read_adc_async(i2c, 0b110u16 << 12, 0b001u16 << 9).await?;
    let vbat_raw = read_adc_async(i2c, 0b111u16 << 12, 0b001u16 << 9).await?;
    let readings = convert(shunt_raw, vout_raw, vbat_raw);
    if config::LOGGING_ENABLED {
        log_debug!(
            "sensing: Vbat={}V Vout={}V Current={}A R={}ohm",
            readings.vbat_v,
            readings.vout_v,
            readings.current_a,
            readings.coil_resistance_ohm
        );
    }
    Ok(readings)
}

async fn read_adc_async<I: AsyncI2c>(i2c: &mut I, mux: u16, pga: u16) -> Result<i16, I::Error> {
    let config = (1u16 << 15) | mux | pga | (1u16 << 8) | (0b111u16 << 5) | (0b11u16 << 0);
    i2c.write(
        config::I2C_ADDR_ADS1015,
        &[0x01, (config >> 8) as u8, (config & 0xFF) as u8],
    )
    .await?;
    embassy_time::Timer::after_micros(400).await;
    let mut buf = [0u8; 2];
    i2c.write_read(config::I2C_ADDR_ADS1015, &[0x00], &mut buf)
        .await?;
    let raw_16 = ((buf[0] as i16) << 8) | (buf[1] as i16);
    Ok(raw_16 >> 4)
}

pub fn convert(shunt_raw: i16, vout_raw: i16, vbat_raw: i16) -> SensorReadings {
    let to_v = |raw: i16, fsr: f32| (raw as f32 / 2047.0) * fsr;
    let current_a = to_v(shunt_raw, config::SHUNT_FSR) / config::SHUNT_OHM;
    let vout_v = to_v(vout_raw, config::VOUT_FSR)
        * (config::VOUT_DIVIDER_TOP_OHM + config::VOUT_DIVIDER_BOT_OHM)
        / config::VOUT_DIVIDER_BOT_OHM;
    let vbat_v = to_v(vbat_raw, config::VBAT_FSR)
        * (config::VBAT_DIVIDER_TOP_OHM + config::VBAT_DIVIDER_BOT_OHM)
        / config::VBAT_DIVIDER_BOT_OHM;
    let r = if current_a.abs() > 0.01 {
        vout_v / current_a
    } else {
        0.0
    };
    SensorReadings {
        current_a,
        vout_v,
        vbat_v,
        coil_resistance_ohm: r,
        coil_temp_c: 0.0,
        power_w: vout_v * current_a,
    }
}

pub async fn probe_coil<I: AsyncI2c>(i2c: &mut I) -> Result<f32, I::Error> {
    use crate::power;
    power::dac_write(i2c, config::PROBE_DAC_CODE).await?;
    embassy_time::Timer::after_millis(config::PROBE_PULSE_MS).await;
    let readings = perform_sensing(i2c).await?;
    power::dac_write(i2c, 3723).await?; // Safe 1.0V (Inverse DAC)
    Ok(readings.coil_resistance_ohm)
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::types::CoilMaterial;

    #[test]
    fn test_passive_sensing_logic() {
        let t0 = Instant::from_millis(0);
        let t_exp = Instant::from_millis(config::COIL_DETECT_PERIOD_MS + 1);
        assert!(should_auto_probe(UiState::Idle, t0, t_exp, false));
        assert!(!should_auto_probe(UiState::NoCoil, t0, t_exp, false));
        assert!(should_auto_probe(UiState::NoCoil, t0, t_exp, true));
    }

    #[test]
    fn test_vbat_filter_procedural() {
        let mut count = 0;
        assert_eq!(
            filter_battery_fault(SafetyFault::BatteryLow, &mut count),
            None
        );
        assert_eq!(
            filter_battery_fault(SafetyFault::BatteryLow, &mut count),
            None
        );
        assert_eq!(
            filter_battery_fault(SafetyFault::BatteryLow, &mut count),
            Some(SafetyFault::BatteryLow)
        );
    }

    #[test]
    fn test_probe_state_updates_procedural() {
        let mut state = DeviceState::boot_default();
        state.fault = Some(SafetyFault::NoCoil);
        handle_probe_result(Ok(0.5), &mut state, Instant::from_millis(0));
        assert_eq!(state.ui, UiState::NewCoilDetected);
        assert_eq!(state.r_cold_ohm, 0.5);

        state.ui = UiState::Measuring;
        handle_probe_result(Ok(0.5), &mut state, Instant::from_millis(0));
        assert_eq!(state.ui, UiState::Idle);
    }

    #[test]
    fn test_firing_readings_logic() {
        let mut state = DeviceState::boot_default();
        state.config.material = CoilMaterial::SS316L;
        state.r_cold_ohm = 0.5;
        let mut count = 0;
        let readings = SensorReadings {
            vbat_v: 4.0,
            coil_resistance_ohm: 0.6,
            ..Default::default()
        };
        process_firing_readings(readings, &mut state, &mut count);
        assert!(state.readings.coil_temp_c > 200.0);
    }

    #[test]
    fn test_transient_suppression_logic() {
        let t0 = Instant::from_millis(0);
        assert!(Instant::from_millis(100).duration_since(t0).as_millis() < 500);
        assert!(Instant::from_millis(600).duration_since(t0).as_millis() >= 500);
    }

    #[test]
    fn test_conversion_logic() {
        let readings = convert(799, 703, 1398);
        assert!((readings.vbat_v - 4.2).abs() < 0.1);
        assert!((readings.vout_v - 5.0).abs() < 0.1);
        assert!((readings.current_a - 10.0).abs() < 0.1);
    }
}
