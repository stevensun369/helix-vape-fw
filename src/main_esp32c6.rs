//! Entry point for the ESP32-C6 hardware.

#![no_std]
#![no_main]

use esp_backtrace as _;

use embassy_time::{Duration, Timer};
use esp_hal::{
    Async,
    clock::{ClockControl, Clocks},
    delay::Delay,
    gpio::{AnyInput, AnyOutput, Io, Level, Pull, RtcPinWithResistors},
    i2c::I2C,
    peripherals::Peripherals,
    prelude::*,
    rtc_cntl::{
        Rtc,
        sleep::{Ext1WakeupSource, RtcSleepConfig, WakeupLevel},
    },
    system::SystemControl,
    timer::timg::TimerGroup,
};

use helix_fw::{
    config,
    i2c_bus::request_oled_off,
    log_info,
    persist::FlashConfigStore,
    state::{FIRE_HELD, SHUTDOWN_COMPLETE, SHUTDOWN_REQUEST},
    tasks,
};
use static_cell::StaticCell;

#[embassy_executor::task]
pub async fn esp32c6_shutdown_task(mut rtc: Rtc<'static>, clocks: &'static Clocks<'static>) {
    // Deep sleep sequence uses RTC domain and a blocking delay for clean shutdown.
    let mut delay = Delay::new(clocks);

    loop {
        // Block until the power manager requests a shutdown.
        SHUTDOWN_REQUEST.wait().await;

        log_info!("System: Executing Deep Sleep Sequence");
        // Request OLED OFF over the arbiter to prevent burn-in before sleeping.
        request_oled_off().await;
        Timer::after(Duration::from_millis(50)).await;

        // Configure deep sleep; RTC keeps only wake sources alive.
        let sleep_config = RtcSleepConfig::deep();
        // RTC wakeup requires pins from the RTC-capable IO block.
        let io = unsafe {
            Io::new(
                esp_hal::peripherals::GPIO::steal(),
                esp_hal::peripherals::IO_MUX::steal(),
            )
        };
        let mut wakeup_pin = io.pins.gpio5;

        // Configure GPIO5 as a high-level wakeup source (Fire button).
        // RtcPinWithResistors is required by the RTC wakeup API.
        let mut pin_config = [(
            &mut wakeup_pin as &mut dyn RtcPinWithResistors,
            WakeupLevel::High,
        )];
        let wakeup_source = Ext1WakeupSource::new(&mut pin_config);

        // Notify the power manager that shutdown is underway.
        SHUTDOWN_COMPLETE.signal(());
        // Enter deep sleep; wake on Fire button press.
        rtc.sleep(&sleep_config, &[&wakeup_source], &mut delay);
    }
}

#[entry]
fn main() -> ! {
    let peripherals = Peripherals::take();
    let system = SystemControl::new(peripherals.SYSTEM);
    // Use boot defaults to ensure the HAL clocks are configured safely.
    let clocks = ClockControl::boot_defaults(system.clock_control).freeze();

    static CLOCKS: StaticCell<Clocks> = StaticCell::new();
    let static_clocks = CLOCKS.init(clocks);

    let timg0 = TimerGroup::new_async(peripherals.TIMG0, static_clocks);
    esp_hal_embassy::init(static_clocks, timg0);

    let rtc = Rtc::new(peripherals.LPWR, None);

    if config::LOGGING_ENABLED {
        log_info!("Helix-FW: ESP32-C6 System Initialized");
    }

    let flash = esp_storage::FlashStorage::new();
    let store = FlashConfigStore {
        flash,
        // Flash partition for sequential storage (2x 4KB sectors).
        range: 0x200000..0x202000,
    };

    let io = Io::new(peripherals.GPIO, peripherals.IO_MUX);
    // GPIO4: EN pin for LM5175 buck-boost (active-high).
    let en_pin = AnyOutput::new(io.pins.gpio4, Level::Low);
    // GPIO5: Fire button input (also RTC wake source).
    let fire_pin = AnyInput::new(io.pins.gpio5, Pull::None);
    // GPIO0-3: UI buttons (K1-K4).
    let minus_pin = AnyInput::new(io.pins.gpio0, Pull::None);
    let plus_pin = AnyInput::new(io.pins.gpio1, Pull::None);
    let back_pin = AnyInput::new(io.pins.gpio2, Pull::None);
    let select_pin = AnyInput::new(io.pins.gpio3, Pull::None);

    // Shared I2C bus for ADS1015, MCP4726, and SSD1306 on GPIO6/7.
    // The bus is owned by the I2C arbiter task to avoid contention.
    let i2c0 = I2C::new_async(
        peripherals.I2C0,
        io.pins.gpio6,
        io.pins.gpio7,
        400.kHz(),
        static_clocks,
    );

    static EXECUTOR: StaticCell<esp_hal_embassy::Executor> = StaticCell::new();
    let executor = EXECUTOR.init(esp_hal_embassy::Executor::new());

    // Unblock control_task which waits on FIRE_HELD at boot.
    // Without this it would never reach the initial loop.
    FIRE_HELD.signal(());

    executor.run(|spawner| {
        // Background sensing task (ADC + probe pulses).
        spawner.spawn(tasks::sensing::sensing_task()).unwrap();
        // Central I2C arbiter owns the bus and executes queued requests.
        spawner
            .spawn(tasks::i2c_arbiter::i2c_arbiter_task(i2c0))
            .unwrap();
        // Power control task (DAC updates + EN pin).
        spawner.spawn(tasks::control::control_task(en_pin)).unwrap();
        // OLED display task (renders into framebuffer, flushes via arbiter).
        spawner.spawn(tasks::display::display_task()).unwrap();
        // Fire button task (gestures, 5-click lock).
        spawner.spawn(tasks::fire::fire_task(fire_pin)).unwrap();
        // Menu input task (K1-K4).
        spawner
            .spawn(tasks::input::input_task(
                minus_pin, plus_pin, back_pin, select_pin,
            ))
            .unwrap();
        // Power management task (config save + sleep timer).
        spawner
            .spawn(tasks::power_mgmt::power_mgmt_task(store))
            .unwrap();
        // Deep sleep task (SSD1306 off + RTC wake).
        spawner
            .spawn(esp32c6_shutdown_task(rtc, static_clocks))
            .unwrap();

        if config::LOGGING_ENABLED {
            log_info!("All tasks spawned. Firmware is running.");
        }
    })
}
