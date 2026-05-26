//! Entry point for the ESP32-C6 hardware.

#![no_std]
#![no_main]

use esp_backtrace as _;

use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::mutex::Mutex;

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

use embedded_hal_async::i2c::I2c as AsyncI2c;
use helix_fw::{config, log_info, persist::FlashConfigStore, state::DEVICE_STATE, tasks};
use static_cell::StaticCell;

#[embassy_executor::task]
pub async fn esp32c6_shutdown_task(
    mut i2c: I2cDevice<'static, NoopRawMutex, I2C<'static, esp_hal::peripherals::I2C0, Async>>,
    mut rtc: Rtc<'static>,
    clocks: &'static Clocks<'static>,
) {
    let mut delay = Delay::new(clocks);

    loop {
        let should_shutdown = {
            let state = DEVICE_STATE.lock().await;
            state.should_shutdown
        };

        if should_shutdown {
            log_info!("System: Executing Deep Sleep Sequence");
            let _ = AsyncI2c::write(&mut i2c, config::I2C_ADDR_SSD1306, &[0x00, 0xAE]).await;
            Timer::after(Duration::from_millis(50)).await;

            let sleep_config = RtcSleepConfig::deep();
            let io = unsafe {
                Io::new(
                    esp_hal::peripherals::GPIO::steal(),
                    esp_hal::peripherals::IO_MUX::steal(),
                )
            };
            let mut wakeup_pin = io.pins.gpio5;

            // Fix: Use the public RtcPinWithResistors trait for the configuration array
            let mut pin_config = [(
                &mut wakeup_pin as &mut dyn RtcPinWithResistors,
                WakeupLevel::High,
            )];
            let wakeup_source = Ext1WakeupSource::new(&mut pin_config);

            rtc.sleep(&sleep_config, &[&wakeup_source], &mut delay);
        }
        Timer::after(Duration::from_millis(100)).await;
    }
}

#[entry]
fn main() -> ! {
    let peripherals = Peripherals::take();
    let system = SystemControl::new(peripherals.SYSTEM);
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
        range: 0x200000..0x202000,
    };

    let io = Io::new(peripherals.GPIO, peripherals.IO_MUX);
    let en_pin = AnyOutput::new(io.pins.gpio4, Level::Low);
    let fire_pin = AnyInput::new(io.pins.gpio5, Pull::None);
    let minus_pin = AnyInput::new(io.pins.gpio0, Pull::None);
    let plus_pin = AnyInput::new(io.pins.gpio1, Pull::None);
    let back_pin = AnyInput::new(io.pins.gpio2, Pull::None);
    let select_pin = AnyInput::new(io.pins.gpio3, Pull::None);

    let i2c0 = I2C::new_async(
        peripherals.I2C0,
        io.pins.gpio6,
        io.pins.gpio7,
        400.kHz(),
        static_clocks,
    );

    static I2C_BUS: StaticCell<
        Mutex<NoopRawMutex, I2C<esp_hal::peripherals::I2C0, esp_hal::Async>>,
    > = StaticCell::new();
    let i2c_bus = I2C_BUS.init(Mutex::new(i2c0));

    let i2c_sensing = I2cDevice::new(i2c_bus);
    let i2c_control = I2cDevice::new(i2c_bus);
    let i2c_shutdown = I2cDevice::new(i2c_bus);

    static EXECUTOR: StaticCell<esp_hal_embassy::Executor> = StaticCell::new();
    let executor = EXECUTOR.init(esp_hal_embassy::Executor::new());

    executor.run(|spawner| {
        spawner
            .spawn(tasks::sensing::sensing_task(i2c_sensing))
            .unwrap();
        spawner
            .spawn(tasks::control::control_task(i2c_control, en_pin))
            .unwrap();
        spawner.spawn(tasks::fire::fire_task(fire_pin)).unwrap();
        spawner
            .spawn(tasks::input::input_task(
                minus_pin, plus_pin, back_pin, select_pin,
            ))
            .unwrap();
        spawner
            .spawn(tasks::power_mgmt::power_mgmt_task(store))
            .unwrap();
        spawner
            .spawn(esp32c6_shutdown_task(i2c_shutdown, rtc, static_clocks))
            .unwrap();

        if config::LOGGING_ENABLED {
            log_info!("All tasks spawned. Firmware is running.");
        }
    })
}
