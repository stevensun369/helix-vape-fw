//! Rendering logic for the SSD1306 OLED display.

use crate::types::{CoilMaterial, DeviceState, MenuItem, SafetyFault, UiState};
use core::fmt::Debug;
use core::fmt::Write;
use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::BinaryColor,
    prelude::*,
    text::Text,
};

pub fn render<D>(target: &mut D, state: &DeviceState)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    // --- 1. FULL-SCREEN FAULT TAKEOVER ---
    if let Some(fault) = state.fault {
        render_fault_screen(target, fault);
        return;
    }

    if state.should_shutdown {
        render_shutdown_screen(target);
        return;
    }

    // --- 2. STANDARD LAYOUTS ---
    match &state.ui {
        UiState::Idle => render_idle(target, state),
        UiState::Locked => render_locked_screen(target),
        UiState::NoCoil => render_no_coil_screen(target),
        UiState::Measuring => render_measuring_screen(target),
        UiState::NewCoilDetected => render_new_coil_prompt(target),
        UiState::PuffSummary => render_puff_summary(target, state),
        UiState::Menu(item) => render_menu(target, state, item),
    }
}

fn render_measuring_screen<D>(target: &mut D)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    // Centered "MEASURING" prompt while the coil probe runs.
    Text::new("MEASURING...", Point::new(35, 35), text_style)
        .draw(target)
        .unwrap();
}

fn render_shutdown_screen<D>(target: &mut D)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    Text::new("SHUTTING", Point::new(40, 25), text_style)
        .draw(target)
        .unwrap();
    Text::new("DOWN...", Point::new(45, 40), text_style)
        .draw(target)
        .unwrap();
}

fn render_no_coil_screen<D>(target: &mut D)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    // User prompt when no atomizer is detected.
    Text::new("CHECK", Point::new(45, 25), text_style)
        .draw(target)
        .unwrap();
    Text::new("ATOMIZER", Point::new(40, 40), text_style)
        .draw(target)
        .unwrap();
}

fn render_idle<D>(target: &mut D, state: &DeviceState)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);

    // 1. Mode Header
    let mode_str = match state.config.material {
        CoilMaterial::Off => "MODE: WATT",
        CoilMaterial::SS316L => "MODE: SS",
        CoilMaterial::Ni200 => "MODE: NI",
        CoilMaterial::Titanium => "MODE: TI",
    };
    Text::new(mode_str, Point::new(0, 10), text_style)
        .draw(target)
        .unwrap();

    // 2. Battery Voltage
    let mut buf = heapless::String::<16>::new();
    let _ = write!(&mut buf, "BAT: {:.1}V", state.readings.vbat_v);
    Text::new(&buf, Point::new(70, 10), text_style)
        .draw(target)
        .unwrap();

    // 3. Primary Value (Temp or Watts)
    let mut buf = heapless::String::<16>::new();
    if state.config.material.is_tc() {
        // TC mode displays temperature setpoint.
        let _ = write!(&mut buf, "{:.0} C", state.config.target_temp_c);
    } else {
        // Wattage mode displays power setpoint.
        let _ = write!(&mut buf, "{:.1} W", state.config.target_watts);
    }
    Text::new(&buf, Point::new(40, 35), text_style)
        .draw(target)
        .unwrap();

    // 4. Coil Resistance
    let mut buf = heapless::String::<20>::new();
    // Format to two decimals to avoid jittery UI updates.
    let _ = write!(&mut buf, "RES: {:.2} ohm", state.r_cold_ohm);
    Text::new(&buf, Point::new(30, 60), text_style)
        .draw(target)
        .unwrap();
}

fn render_locked_screen<D>(target: &mut D)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    // Explicit lock message to prevent accidental firing.
    Text::new("DEVICE", Point::new(45, 25), text_style)
        .draw(target)
        .unwrap();
    Text::new("LOCKED", Point::new(45, 40), text_style)
        .draw(target)
        .unwrap();
    Text::new("(CLICK 5X)", Point::new(35, 60), text_style)
        .draw(target)
        .unwrap();
}

fn render_fault_screen<D>(target: &mut D, fault: SafetyFault)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    let (msg1, msg2) = match fault {
        SafetyFault::BatteryLow => ("LOW", "BATTERY"),
        SafetyFault::ShortCircuit => ("SHORT", "CIRCUIT"),
        SafetyFault::Timeout => ("PUFF", "TIMEOUT"),
        SafetyFault::NoCoil => ("CHECK", "ATOMIZER"),
    };

    // Full-screen fault prevents user interaction ambiguity.
    Text::new(msg1, Point::new(50, 25), text_style)
        .draw(target)
        .unwrap();
    Text::new(msg2, Point::new(40, 40), text_style)
        .draw(target)
        .unwrap();
}

fn render_new_coil_prompt<D>(target: &mut D)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    // Explicit prompt to avoid accidental resistance reuse.
    Text::new("NEW COIL?", Point::new(35, 20), text_style)
        .draw(target)
        .unwrap();
    Text::new("K1/K2: SAME", Point::new(10, 45), text_style)
        .draw(target)
        .unwrap();
    Text::new("K3/K4: NEW ", Point::new(70, 45), text_style)
        .draw(target)
        .unwrap();
}

fn render_puff_summary<D>(target: &mut D, state: &DeviceState)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    // Puff summary displays duration and peak temp (if in TC mode).
    Text::new("PUFF STATS", Point::new(35, 10), text_style)
        .draw(target)
        .unwrap();

    // Duration (converted from ms to seconds)
    let mut buf = heapless::String::<16>::new();
    let _ = write!(
        &mut buf,
        "TIME: {:.1}s",
        state.last_puff.duration_ms as f32 / 1000.0
    );
    Text::new(&buf, Point::new(10, 30), text_style)
        .draw(target)
        .unwrap();

    // Peak Temperature (Only shown if user was in a TC mode)
    if state.config.material.is_tc() {
        // Only show temperature when TC mode was active.
        let mut buf = heapless::String::<24>::new();
        let _ = write!(&mut buf, "PEAK: {:.0} C", state.last_puff.peak_temp_c);
        Text::new(&buf, Point::new(10, 50), text_style)
            .draw(target)
            .unwrap();
    }
}

fn render_menu<D>(target: &mut D, _state: &DeviceState, item: &MenuItem)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    // Menu screens are simple two-line prompts to keep UI deterministic.
    let (title, prompt) = match item {
        MenuItem::MaterialSelect => ("MATERIAL", "SET TYPE"),
        MenuItem::TcTemp => ("TARGET TEMP", "SET C"),
        MenuItem::ReMeasure => ("RE-MEASURE?", "(+/-) TO PROBE"),
    };
    Text::new(title, Point::new(0, 10), text_style)
        .draw(target)
        .unwrap();
    Text::new(prompt, Point::new(30, 40), text_style)
        .draw(target)
        .unwrap();
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::config;
    use crate::display_buffer::OledFramebuffer;
    use crate::types::{CoilMaterial, DeviceState, MenuItem, PuffData, SafetyFault, UiState};

    fn blank_state() -> DeviceState {
        DeviceState::boot_default()
    }

    fn rendered(state: &DeviceState) -> [u8; config::OLED_BUFFER_SIZE] {
        let mut fb = OledFramebuffer::new();
        render(&mut fb, state);
        *fb.buffer()
    }

    // Every UiState variant (no fault) must render without panicking and produce
    // a non-empty buffer (something was drawn).
    #[test]
    fn test_all_ui_states_render_without_panic() {
        let states = [
            UiState::Idle,
            UiState::Locked,
            UiState::NoCoil,
            UiState::Measuring,
            UiState::NewCoilDetected,
            UiState::PuffSummary,
            UiState::Menu(MenuItem::MaterialSelect),
            UiState::Menu(MenuItem::TcTemp),
            UiState::Menu(MenuItem::ReMeasure),
        ];
        for ui in &states {
            let mut state = blank_state();
            state.fault = None;
            state.ui = ui.clone();
            state.last_puff = PuffData {
                duration_ms: 1200,
                peak_temp_c: 240.0,
            };
            let buf = rendered(&state);
            assert!(
                buf.iter().any(|&b| b != 0),
                "UiState {:?} rendered an empty buffer",
                ui
            );
        }
    }

    // A fault must take over the entire screen regardless of the UI state.
    #[test]
    fn test_fault_screen_overrides_ui() {
        let mut no_fault = blank_state();
        no_fault.fault = None;
        no_fault.ui = UiState::Idle;

        let mut with_fault = blank_state();
        with_fault.fault = Some(SafetyFault::BatteryLow);
        with_fault.ui = UiState::Idle;

        // Buffers must differ — fault changes what is drawn.
        assert_ne!(
            rendered(&no_fault),
            rendered(&with_fault),
            "fault screen must differ from normal idle screen"
        );
    }

    // All four fault variants must render without panicking.
    #[test]
    fn test_all_fault_variants_render() {
        let faults = [
            SafetyFault::BatteryLow,
            SafetyFault::ShortCircuit,
            SafetyFault::Timeout,
            SafetyFault::NoCoil,
        ];
        for fault in &faults {
            let mut state = blank_state();
            state.fault = Some(*fault);
            let buf = rendered(&state);
            assert!(
                buf.iter().any(|&b| b != 0),
                "fault {:?} rendered an empty buffer",
                fault
            );
        }
    }

    // TC puff summary must include peak temperature; wattage mode must not crash.
    #[test]
    fn test_puff_summary_tc_vs_wattage() {
        let mut tc_state = blank_state();
        tc_state.fault = None;
        tc_state.ui = UiState::PuffSummary;
        tc_state.config.material = CoilMaterial::SS316L;
        tc_state.last_puff = PuffData {
            duration_ms: 2000,
            peak_temp_c: 250.0,
        };

        let mut watt_state = blank_state();
        watt_state.fault = None;
        watt_state.ui = UiState::PuffSummary;
        watt_state.config.material = CoilMaterial::Off;
        watt_state.last_puff = PuffData {
            duration_ms: 2000,
            peak_temp_c: 0.0,
        };

        // TC mode renders extra temperature line → buffers differ.
        assert_ne!(
            rendered(&tc_state),
            rendered(&watt_state),
            "TC puff summary should differ from wattage puff summary"
        );
    }
}
