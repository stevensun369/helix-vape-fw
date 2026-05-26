//! I2C arbiter core logic (testable on host).
//!
//! The task wrapper lives in `src/tasks/i2c_arbiter.rs`; this module contains
//! the request handling logic so it can be unit-tested under the `std` feature.

use crate::config;
use crate::i2c_bus::{I2cRequest, OLED_RESPONSE, PROBE_RESPONSE, SENSING_RESPONSE};
use crate::sensing;
use embedded_hal_async::i2c::I2c;

/// Executes a single queued I2C request and signals the corresponding response.
pub async fn handle_request<I: I2c>(i2c: &mut I, request: I2cRequest) {
    match request {
        I2cRequest::PerformSensing => {
            let res = sensing::perform_sensing(i2c).await.ok();
            SENSING_RESPONSE.signal(res);
        }
        I2cRequest::ProbeCoil => {
            let res = sensing::probe_coil(i2c).await.ok();
            PROBE_RESPONSE.signal(res);
        }
        I2cRequest::OledOff => {
            // 0xAE is the SSD1306 "display off" command.
            let _ = i2c.write(config::I2C_ADDR_SSD1306, &[0x00, 0xAE]).await;
            OLED_RESPONSE.signal(());
        }
    }
}

/// Send the SSD1306 initialization sequence.
///
/// Must be called once before any flush. Uses horizontal addressing mode so
/// the framebuffer can be written as a linear stream matching the page layout
/// in `display_buffer::OledFramebuffer`.
pub async fn init_display<I: I2c>(i2c: &mut I) {
    // Control byte 0x00: Co=0, D/C#=0 — all following bytes are commands.
    let init: &[u8] = &[
        0x00, // Control byte
        0xAE, // Display off
        0xD5, 0x80, // Clock divide ratio / oscillator frequency
        0xA8, 0x3F, // Multiplex ratio (63 for 64-row display)
        0xD3, 0x00, // Display offset: 0
        0x40, // Start line: 0
        0x8D, 0x14, // Charge pump: enabled
        0x20, 0x00, // Memory addressing: horizontal mode
        0xA1, // Segment re-map: col 127 → SEG0 (left-to-right)
        0xC8, // COM scan direction: remapped (top-to-bottom)
        0xDA, 0x12, // COM pins hardware config (alt, no L/R remap)
        0x81, 0xCF, // Contrast
        0xD9, 0xF1, // Pre-charge period
        0xDB, 0x40, // VCOMH deselect level
        0xA4, // Resume: follow RAM content
        0xA6, // Normal display (not inverted)
        0xAF, // Display on
    ];
    let _ = i2c.write(config::I2C_ADDR_SSD1306, init).await;
}

/// Flush a full framebuffer to the SSD1306 in horizontal-addressed format.
///
/// Sets the column and page address windows first, then streams the 1024-byte
/// buffer in `OLED_CHUNK_BYTES`-sized packets to stay within I2C buffer limits.
pub async fn flush_display<I: I2c>(i2c: &mut I, buffer: &[u8; config::OLED_BUFFER_SIZE]) {
    // Set column 0–127 and page 0–7 so the pointer auto-increments correctly.
    let setup = [
        0x00,
        0x21, // Column address command
        0x00,
        (config::OLED_PHYS_COLS - 1) as u8,
        0x22, // Page address command
        0x00,
        config::OLED_PAGE_COUNT - 1,
    ];
    let _ = i2c.write(config::I2C_ADDR_SSD1306, &setup).await;

    // Send framebuffer in small chunks prefixed with the data control byte.
    let mut packet = [0u8; config::OLED_CHUNK_BYTES + 1];
    packet[0] = 0x40;
    for chunk in buffer.chunks(config::OLED_CHUNK_BYTES) {
        packet[1..1 + chunk.len()].copy_from_slice(chunk);
        let _ = i2c
            .write(config::I2C_ADDR_SSD1306, &packet[..1 + chunk.len()])
            .await;
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::i2c_bus::{OLED_RESPONSE, PROBE_RESPONSE, SENSING_RESPONSE};
    use core::convert::Infallible;
    use embedded_hal::i2c::Operation;

    struct MockI2c {
        reads: heapless::Deque<[u8; 2], 8>,
        writes: heapless::Deque<heapless::Vec<u8, 32>, 32>,
    }

    impl MockI2c {
        fn new(reads: &[[u8; 2]]) -> Self {
            let mut q = heapless::Deque::new();
            for r in reads {
                q.push_back(*r).ok();
            }
            Self {
                reads: q,
                writes: heapless::Deque::new(),
            }
        }
    }

    impl embedded_hal_async::i2c::ErrorType for MockI2c {
        type Error = Infallible;
    }

    impl embedded_hal_async::i2c::I2c for MockI2c {
        async fn transaction(
            &mut self,
            _address: embedded_hal_async::i2c::SevenBitAddress,
            operations: &mut [Operation<'_>],
        ) -> Result<(), Self::Error> {
            for op in operations {
                match op {
                    Operation::Write(buf) => {
                        let mut out = heapless::Vec::<u8, 32>::new();
                        for b in buf.iter().copied() {
                            out.push(b).ok();
                        }
                        self.writes.push_back(out).ok();
                    }
                    Operation::Read(buf) => {
                        let data = self.reads.pop_front().unwrap_or([0u8; 2]);
                        buf.copy_from_slice(&data);
                    }
                }
            }
            Ok(())
        }
    }

    #[pollster::test]
    async fn handle_request_sensing_and_oled() {
        // 12-bit raw values: 799, 703, 1398 (left-aligned in 16-bit register).
        let reads = [[0x31, 0xF0], [0x2B, 0xF0], [0x57, 0x70]];
        let mut i2c = MockI2c::new(&reads);

        SENSING_RESPONSE.reset();
        handle_request(&mut i2c, I2cRequest::PerformSensing).await;
        let readings = SENSING_RESPONSE.wait().await.expect("missing readings");
        assert!((readings.vbat_v - 4.2).abs() < 0.1);

        OLED_RESPONSE.reset();
        handle_request(&mut i2c, I2cRequest::OledOff).await;
        OLED_RESPONSE.wait().await;
    }

    #[pollster::test]
    async fn flush_display_writes_commands_and_data() {
        let mut i2c = MockI2c::new(&[]);
        let mut buffer = [0u8; config::OLED_BUFFER_SIZE];
        buffer[0] = 0xAA;

        flush_display(&mut i2c, &buffer).await;
        let first = i2c.writes.pop_front().expect("missing setup write");
        assert_eq!(first[0], 0x00);
        assert_eq!(first[1], 0x21);
        let data = i2c.writes.pop_front().expect("missing data write");
        assert_eq!(data[0], 0x40);
        // First data byte of the first chunk must match buffer[0].
        assert_eq!(data[1], 0xAA);
    }

    #[pollster::test]
    async fn init_display_sends_correct_sequence() {
        let mut i2c = MockI2c::new(&[]);
        init_display(&mut i2c).await;

        let write = i2c.writes.pop_front().expect("missing init write");
        assert_eq!(write[0], 0x00, "control byte must be 0x00 (command mode)");
        assert_eq!(write[1], 0xAE, "first command must be display-off");
        assert_eq!(*write.last().unwrap(), 0xAF, "last command must be display-on");
        // Horizontal addressing mode must be set (0x20 followed by 0x00).
        let bytes: &[u8] = &write;
        let ha_pos = bytes.windows(2).position(|w| w == [0x20, 0x00]);
        assert!(ha_pos.is_some(), "horizontal addressing mode command missing");
    }

    // ProbeCoil request must signal PROBE_RESPONSE with a valid resistance.
    #[pollster::test]
    async fn handle_request_probe_coil() {
        let reads = [[0x31, 0xF0], [0x2B, 0xF0], [0x57, 0x70]];
        let mut i2c = MockI2c::new(&reads);

        PROBE_RESPONSE.reset();
        handle_request(&mut i2c, I2cRequest::ProbeCoil).await;
        let r = PROBE_RESPONSE.wait().await;
        assert!(r.is_some(), "probe response must be present");
        let r = r.unwrap();
        assert!(r > 0.3 && r < 0.7, "expected ~0.49 Ω, got {}", r);
    }
}
