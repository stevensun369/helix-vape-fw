//! Rendering logic for the SSD1306 OLED display.

use crate::types::{CoilMaterial, DeviceState, MenuItem, SafetyFault, UiState};
use core::fmt::Debug;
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
    // --- 1. FULL-SCREEN LOCKED MODE ---
    if state.config.is_locked {
        render_locked_screen(target);
        return;
    }

    // --- 2. FULL-SCREEN FAULT TAKEOVER ---
    if let Some(fault) = state.fault {
        render_fault_screen(target, fault);
        return;
    }

    // --- 3. STANDARD LAYOUTS ---
    match &state.ui {
        UiState::Idle => render_idle(target, state),
        UiState::NewCoilDetected => render_new_coil_prompt(target),
        UiState::PuffSummary => render_puff_summary(target, state),
        UiState::Menu(item) => render_menu(target, state, item),
    }
}

fn render_idle<D>(target: &mut D, state: &DeviceState)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);

    let mode_str = match state.config.material {
        CoilMaterial::Off => "MODE: WATT",
        CoilMaterial::SS316L => "MODE: SS",
        CoilMaterial::Ni200 => "MODE: NI",
        CoilMaterial::Titanium => "MODE: TI",
    };
    Text::new(mode_str, Point::new(0, 10), text_style)
        .draw(target)
        .unwrap();

    Text::new("BAT: 4.1V", Point::new(70, 10), text_style)
        .draw(target)
        .unwrap();

    if state.config.material.is_tc() {
        // Show big target temp
        Text::new("200 C", Point::new(40, 35), text_style)
            .draw(target)
            .unwrap();
    } else {
        // Show big target watts
        Text::new("35.0 W", Point::new(40, 35), text_style)
            .draw(target)
            .unwrap();
    }

    Text::new("RES: 0.15 ohm", Point::new(30, 60), text_style)
        .draw(target)
        .unwrap();
}

fn render_locked_screen<D>(target: &mut D)
where
    D: DrawTarget<Color = BinaryColor>,
    D::Error: Debug,
{
    let text_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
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
    Text::new("PUFF STATS", Point::new(35, 10), text_style)
        .draw(target)
        .unwrap();

    // Duration
    Text::new("TIME: 2.4s", Point::new(10, 30), text_style)
        .draw(target)
        .unwrap();

    // Energy/Temp
    if state.config.material.is_tc() {
        Text::new("PEAK: 210 C", Point::new(10, 50), text_style)
            .draw(target)
            .unwrap();
    } else {
        Text::new("ENERGY: 85J", Point::new(10, 50), text_style)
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
    let title = match item {
        MenuItem::WattControl => "MAX POWER",
        MenuItem::MaterialSelect => "MATERIAL",
        MenuItem::TcTemp => "TARGET TEMP",
    };
    Text::new(title, Point::new(0, 10), text_style)
        .draw(target)
        .unwrap();
}
