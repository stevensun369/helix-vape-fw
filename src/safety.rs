//! Safety monitoring and coil validation logic.
//!
//! ### 📘 Physical Context:
//! This module is the "Safety Fuse" of the device. It continuously monitors
//! the battery and the atomizer for dangerous conditions. If any limit is
//! breached, it returns a `SafetyFault`, which causes the control task
//! to kill the Enable (EN) pin instantly.

use crate::config;
use crate::log_error;
use crate::types::{SafetyFault, SensorReadings};
use embassy_time::Instant;

/// Stateless check run during every firing cycle (20 times per second).
///
/// Takes `now` explicitly to decouple timing logic from `Instant::now()` calls,
/// making the function testable without a time driver.
///
/// Returns `Some(fault)` if any hardware safety limit is breached.
pub fn check(
    readings: &SensorReadings,
    fire_started_at: Instant,
    now: Instant,
) -> Option<SafetyFault> {
    // --- 1. Battery Voltage Cutoff ---
    // Why: Lithium cells can be permanently damaged (or catch fire later)
    //      if discharged below ~3.0V. We use 3.4V as a conservative floor.
    //      This also provides a safety margin for "voltage sag" under high load.
    if readings.vbat_v < config::VBAT_CUTOFF_V {
        if config::LOGGING_ENABLED {
            log_error!("safety: Battery Low ({}V)", readings.vbat_v);
        }
        return Some(SafetyFault::BatteryLow);
    }

    // --- 2. Maximum Fire Timeout ---
    // Why: Prevents accidental "pocket-firing." If the button is held for
    //      more than 10 seconds, we stop the heater.
    if now.duration_since(fire_started_at).as_millis() as u64 > config::MAX_FIRE_MS {
        if config::LOGGING_ENABLED {
            log_error!("safety: Fire Timeout reached");
        }
        return Some(SafetyFault::Timeout);
    }

    // --- 3. Short Circuit Protection ---
    // Why: If the coil wire touches the metal casing, resistance drops to near-zero.
    //      This would pull massive current (80A+) from the battery.
    // Threshold: 0.05 ohms.
    if readings.coil_resistance_ohm < config::SHORT_CIRCUIT_OHM {
        if config::LOGGING_ENABLED {
            log_error!(
                "safety: Short Circuit ({}ohm)",
                readings.coil_resistance_ohm
            );
        }
        return Some(SafetyFault::ShortCircuit);
    }

    // --- 4. Open Circuit Protection (No Coil) ---
    // Why: Detects if the coil is disconnected or snapped.
    if readings.coil_resistance_ohm > config::NO_COIL_OHM {
        if config::LOGGING_ENABLED {
            log_error!("safety: No Coil detected during fire");
        }
        return Some(SafetyFault::NoCoil);
    }

    None
}

/// Evaluates a raw coil resistance measurement from an idle "Probe" pulse.
///
/// Returns `Ok(resistance)` if valid, or `Err(fault)` if dangerous.
pub fn evaluate_probe(r_ohm: f32) -> Result<f32, SafetyFault> {
    // Probe results use the same thresholds as active firing checks.
    if r_ohm < config::SHORT_CIRCUIT_OHM {
        Err(SafetyFault::ShortCircuit)
    } else if r_ohm > config::NO_COIL_OHM {
        Err(SafetyFault::NoCoil)
    } else {
        Ok(r_ohm)
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;

    /// 🛠️ SPEC TEST: Battery Floor
    /// RATIONALE: Verify that 3.41V is OK, but 3.39V triggers a fault as per helix-fw-1.0.md.
    /// We must set a valid resistance (0.5) to avoid triggering ShortCircuit.
    #[test]
    fn test_battery_boundary() {
        let now = Instant::from_millis(0);
        let readings = SensorReadings {
            vbat_v: 3.41,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        assert!(
            check(&readings, now, now).is_none(),
            "Valid battery and resistance failed check"
        );

        let low_readings = SensorReadings {
            vbat_v: 3.39,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        assert_eq!(
            check(&low_readings, now, now),
            Some(SafetyFault::BatteryLow)
        );
    }

    /// 🛠️ SPEC TEST: Short Circuit Threshold
    /// RATIONALE: Verify the 0.05 ohm limit defined in the production specification.
    #[test]
    fn test_short_circuit_boundary() {
        let now = Instant::from_millis(0);
        let readings = SensorReadings {
            vbat_v: 3.7,
            coil_resistance_ohm: 0.06,
            ..Default::default()
        };
        assert!(check(&readings, now, now).is_none());

        let short_readings = SensorReadings {
            vbat_v: 3.7,
            coil_resistance_ohm: 0.04,
            ..Default::default()
        };
        assert_eq!(
            check(&short_readings, now, now),
            Some(SafetyFault::ShortCircuit)
        );
    }

    /// 🛠️ SPEC TEST: Probe Logic
    /// RATIONALE: High resistance (e.g. 5.0 ohms) must be detected as a missing atomizer.
    #[test]
    fn test_probe_validation() {
        assert!(evaluate_probe(5.0).is_err());
        assert_eq!(evaluate_probe(0.5).unwrap(), 0.5);
    }

    #[test]
    fn test_timeout_fault() {
        let fire_started = Instant::from_millis(0);
        let now = Instant::from_millis(config::MAX_FIRE_MS + 1);
        let readings = SensorReadings {
            vbat_v: 4.0,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        assert_eq!(
            check(&readings, fire_started, now),
            Some(SafetyFault::Timeout)
        );
    }

    #[test]
    fn test_no_coil_fault() {
        let now = Instant::from_millis(0);
        let readings = SensorReadings {
            vbat_v: 4.0,
            coil_resistance_ohm: config::NO_COIL_OHM + 0.1,
            ..Default::default()
        };
        assert_eq!(
            check(&readings, now, now),
            Some(SafetyFault::NoCoil)
        );
    }

    #[test]
    fn test_probe_threshold_edges() {
        assert_eq!(
            evaluate_probe(config::SHORT_CIRCUIT_OHM).unwrap(),
            config::SHORT_CIRCUIT_OHM
        );
        assert_eq!(
            evaluate_probe(config::NO_COIL_OHM).unwrap(),
            config::NO_COIL_OHM
        );
    }

    // check() uses `>` for timeout, so exactly at MAX_FIRE_MS must NOT fault.
    #[test]
    fn test_timeout_exact_boundary() {
        let fire_start = Instant::from_millis(0);
        let readings = SensorReadings {
            vbat_v: 4.0,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        assert!(
            check(&readings, fire_start, Instant::from_millis(config::MAX_FIRE_MS)).is_none(),
            "exact timeout should not yet fault"
        );
        assert_eq!(
            check(
                &readings,
                fire_start,
                Instant::from_millis(config::MAX_FIRE_MS + 1)
            ),
            Some(SafetyFault::Timeout)
        );
    }

    // Battery low is checked before short circuit — lowest voltage wins.
    #[test]
    fn test_fault_priority_battery_over_short() {
        let now = Instant::from_millis(0);
        let readings = SensorReadings {
            vbat_v: 3.0,                  // triggers BatteryLow
            coil_resistance_ohm: 0.001,   // would trigger ShortCircuit
            ..Default::default()
        };
        assert_eq!(check(&readings, now, now), Some(SafetyFault::BatteryLow));
    }

    // Once conditions recover the check must return None again.
    #[test]
    fn test_fault_recovery() {
        let now = Instant::from_millis(0);
        let bad = SensorReadings {
            vbat_v: 3.0,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        assert!(check(&bad, now, now).is_some());

        let good = SensorReadings {
            vbat_v: 4.0,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        assert!(check(&good, now, now).is_none());
    }
}
