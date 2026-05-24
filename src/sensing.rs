//! Logic for converting raw ADC bit-values into physical units (Volts, Amps, Ohms).
//!
//! ### 📘 Physical Context:
//! The device uses an ADS1015 (12-bit ADC) to monitor three critical points:
//! 1. **The Shunt:** A 10mOhm resistor in series with the coil. We measure the voltage drop
//!    across it to find the current (I = V / R).
//! 2. **Vout:** The output voltage of the buck-boost regulator. Since it can reach 10V,
//!    we use a resistor divider (120k / 47k) to bring it into a safe range for the ADC.
//! 3. **Vbat:** The battery voltage. We use a 100k / 200k divider to monitor the cell.

use crate::config;
use crate::types::SensorReadings;
use crate::{log_debug, log_trace};
use embedded_hal_async::i2c::I2c as AsyncI2c;

/// High-level function to sample all sensors.
///
/// This coordinates three separate ADC reads (Shunt, Vout, Vbat) in sequence.
/// In "One-Shot" mode, each read involves:
/// 1. Sending a 'Start' command over I2C to the ADS1015.
/// 2. Waiting for the chip to sample the analog pin (~400 microseconds).
/// 3. Fetching the 12-bit result.
pub async fn perform_sensing<I: AsyncI2c>(i2c: &mut I) -> Result<SensorReadings, I::Error> {
    if config::LOGGING_ENABLED {
        log_trace!("sensing: starting cycle");
    }

    // --- CHANNEL 1: CURRENT SHUNT (Differential A0/A1) ---
    // Mux 0x0000 = Positive pin is A0, Negative pin is A1.
    // PGA 0x0A00 = Range is +/- 0.256V (Best resolution for small shunt drops).
    let shunt_raw = read_adc_async(i2c, 0x0000, 0x0A00).await?;

    // --- CHANNEL 2: VOUT (Single-Ended A2) ---
    // Mux 0x6000 = Input is pin A2 compared to Ground.
    // PGA 0x0200 = Range is +/- 4.096V (Safe for the 2.8V max output of the 120k/47k divider).
    let vout_raw = read_adc_async(i2c, 0x6000, 0x0200).await?;

    // --- CHANNEL 3: VBAT (Single-Ended A3) ---
    // Mux 0x7000 = Input is pin A3 compared to Ground.
    // PGA 0x0200 = Range is +/- 4.096V (Safe for the 2.8V max output of the 100k/200k divider).
    let vbat_raw = read_adc_async(i2c, 0x7000, 0x0200).await?;

    // Pass the raw bit values to the physical math engine.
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

/// Communicates with the ADS1015 over I2C to perform a single measurement.
///
/// **Parameters:**
/// - `mux`: Bits 14-12 of the config register. Determines which pin to read.
/// - `pga`: Bits 11-9 of the config register. Determines the voltage scale (Gain).
async fn read_adc_async<I: AsyncI2c>(i2c: &mut I, mux: u16, pga: u16) -> Result<i16, I::Error> {
    // 🔍 ADS1015 Config Register Bitmask Construction:
    // [15]     OS:    1     (Begin single conversion)
    // [14:12]  MUX:   mux   (Channel selection)
    // [11:9]   PGA:   pga   (Voltage range)
    // [8]      MODE:  1     (Single-shot mode - lower power)
    // [7:5]    DR:    111   (3300 Samples Per Second - fastest)
    // [4:0]    COMP:  00011 (Disable comparator logic)
    let config = 0x8000 | mux | pga | 0x0100 | 0x00E0 | 0x0003;

    // Step 1: Write to Config Register (Register Address 0x01).
    // The chip expects 3 bytes: [Address, Byte_High, Byte_Low]
    i2c.write(0x48, &[0x01, (config >> 8) as u8, (config & 0xFF) as u8])
        .await?;

    // Step 2: Wait for conversion.
    // At 3300 SPS, conversion takes ~300us. We wait 400us for safety.
    embassy_time::Timer::after_micros(400).await;

    // Step 3: Read from Conversion Register (Register Address 0x00).
    let mut buf = [0u8; 2];
    // We send 0x00 to "point" at the register, then read 2 bytes back.
    i2c.write_read(0x48, &[0x00], &mut buf).await?;

    // 🔍 Byte Reassembly:
    // The ADS1015 is 12-bit, but it sends data left-justified in 16 bits.
    // [ D11 D10 D9 D8 D7 D6 D5 D4 | D3 D2 D1 D0 0 0 0 0 ]
    let raw_16 = ((buf[0] as i16) << 8) | (buf[1] as i16);

    // Shift right by 4 to get the actual 12-bit signed integer (-2048 to 2047).
    Ok(raw_16 >> 4)
}

/// Pure math function that converts ADC bits to physical Volts, Amps, and Ohms.
///
/// ### 🧮 Computations:
/// 1. **ADC Step:** `Step_V = FSR / 2047`.
/// 2. **Resistor Divider:** `V_actual = V_adc * (R_top + R_bot) / R_bot`.
pub fn convert(shunt_raw: i16, vout_raw: i16, vbat_raw: i16) -> SensorReadings {
    // Local helper to turn raw bits into voltage.
    // FSR is the "Full Scale Range" selected in perform_sensing.
    let to_v = |raw: i16, fsr: f32| (raw as f32 / 2047.0) * fsr;

    // --- 1. Current Shunt Calculation ---
    // V_drop = drop across 10mOhm resistor.
    let v_shunt = to_v(shunt_raw, 0.256);
    // Ohm's Law: I = V / R. (e.g. 0.1V / 0.010ohm = 10 Amps).
    let current_a = v_shunt / config::SHUNT_OHM;

    // --- 2. Vout Divider Calculation ---
    // Divider: 120k top / 47k bottom.
    // Ratio = 47 / (120 + 47) = 0.2814.
    // Physical_V = Divider_V / 0.2814.
    let v_vout_div = to_v(vout_raw, 4.096);
    let vout_v = v_vout_div * (config::VOUT_DIVIDER_TOP_OHM + config::VOUT_DIVIDER_BOT_OHM)
        / config::VOUT_DIVIDER_BOT_OHM;

    // --- 3. Vbat Divider Calculation ---
    // Divider: 100k top / 200k bottom.
    // Ratio = 200 / (100 + 200) = 0.666...
    // Physical_V = Divider_V / 0.666.
    let v_vbat_div = to_v(vbat_raw, 4.096);
    let vbat_v = v_vbat_div * (config::VBAT_DIVIDER_TOP_OHM + config::VBAT_DIVIDER_BOT_OHM)
        / config::VBAT_DIVIDER_BOT_OHM;

    // --- 4. Live Resistance ---
    // Ohm's Law: R = V / I.
    // We only calculate if current is significant (>10mA) to avoid noise or division by zero.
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
        coil_temp_c: 0.0,            // This is updated in power.rs using TCR logic.
        power_w: vout_v * current_a, // P = V * I
    }
}

/// Performs the "Ohm Check" procedure.
/// Briefly pulses the DAC and reads the ADC to calibrate the coil's cold resistance.
pub async fn probe_coil<I: AsyncI2c>(i2c: &mut I) -> Result<f32, I::Error> {
    use crate::power;
    // Step 1: Briefly enable the buck-boost at a safe, low voltage.
    power::dac_write(i2c, config::PROBE_DAC_CODE).await?;

    // Step 2: 100ms pause to let components stabilize.
    embassy_time::Timer::after_millis(config::PROBE_PULSE_MS).await;

    // Step 3: Take the physical measurement.
    let readings = perform_sensing(i2c).await?;

    // Step 4: Turn power OFF immediately.
    power::dac_write(i2c, 0).await?;

    Ok(readings.coil_resistance_ohm)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 🛠️ SPEC TEST: Physical Unit Conversion
    /// RATIONALE: We verify that the resistor divider and shunt math correctly handles
    ///      the conversion from ADC "counts" to real Volts and Amps as defined in helix-fw-1.0.md.
    #[test]
    fn test_conversion_logic() {
        // SCENARIO:
        // - 10A current (results in ~800 ADC counts at 0.256V range).
        // - 5.0V output (results in ~703 ADC counts at 4.096V range after 0.281 divider).
        // - 4.2V battery (results in ~1398 ADC counts at 4.096V range after 0.666 divider).
        let readings = convert(799, 703, 1398);

        // Tolerance is 0.1V/A to account for float precision and the 12-bit ADC quantization.
        assert!(
            (readings.vbat_v - 4.2).abs() < 0.1,
            "Battery math failed: Expected 4.2V"
        );
        assert!(
            (readings.vout_v - 5.0).abs() < 0.1,
            "Output math failed: Expected 5.0V"
        );
        assert!(
            (readings.current_a - 10.0).abs() < 0.1,
            "Current math failed: Expected 10A"
        );
        assert!(
            (readings.coil_resistance_ohm - 0.5).abs() < 0.05,
            "Resistance failed: Expected 0.5ohm"
        );
    }

    /// 🛠️ SPEC TEST: Zero/Noise Tolerance
    /// RATIONALE: Real ADCs fluctuate near zero. We must ensure the code
    ///      doesn't crash (division by zero) when the device is idle.
    #[test]
    fn test_zero_readings() {
        let readings = convert(0, 0, 0);
        assert_eq!(readings.current_a, 0.0);
        assert_eq!(readings.coil_resistance_ohm, 0.0); // Should be exactly 0, not Infinity.
    }

    /// 🛠️ SPEC TEST: ADC 12-bit Range Limits
    /// RATIONALE: Verify the math handles the "Full Scale" positive limit correctly (2047 counts).
    #[test]
    fn test_maximum_limits() {
        let readings = convert(2047, 2047, 2047);
        // On the +/- 0.256V range, 2047 counts is exactly 0.256V.
        // Current = 0.256V / 0.010ohm = 25.6 Amps.
        assert!((readings.current_a - 25.6).abs() < 0.1);
    }
}
