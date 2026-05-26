//! SSD1306 framebuffer for embedded-graphics in portrait orientation.
//!
//! The SSD1306 GDDRAM is physically 128 columns × 64 rows (landscape). This
//! display is mounted 90° clockwise, so the logical canvas is 64 wide × 128
//! tall. Pixel writes are rotated in software:
//!
//!   logical (lx, ly)  →  physical col = ly,  physical row = (63 − lx)
//!
//! This maps logical top-left (0,0) to physical bottom-left and keeps text
//! upright when the board is in portrait orientation. If the image appears
//! mirrored or flipped, swap the segment remap / COM scan direction bytes in
//! `i2c_arbiter::init_display`, or change the formula to the CCW variant:
//!   physical col = (127 − ly),  physical row = lx

use crate::config;
use core::convert::Infallible;
use embedded_graphics::{
    geometry::{OriginDimensions, Size},
    pixelcolor::BinaryColor,
    prelude::{DrawTarget, Pixel},
};

/// Raw SSD1306 framebuffer in physical GDDRAM layout.
///
/// The buffer is always 1024 bytes (128 cols × 8 pages × 1 bit/pixel).
/// Logical access goes through the `DrawTarget` impl which applies the
/// 90° CW rotation. Use `buffer()` to get the raw bytes for I2C flushing.
#[derive(Clone, Copy)]
pub struct OledFramebuffer {
    buffer: [u8; config::OLED_BUFFER_SIZE],
}

impl OledFramebuffer {
    pub const fn new() -> Self {
        Self {
            buffer: [0u8; config::OLED_BUFFER_SIZE],
        }
    }

    pub fn clear(&mut self) {
        self.buffer.fill(0);
    }

    pub fn buffer(&self) -> &[u8; config::OLED_BUFFER_SIZE] {
        &self.buffer
    }
}

impl Default for OledFramebuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl OriginDimensions for OledFramebuffer {
    fn size(&self) -> Size {
        // Logical canvas: portrait orientation.
        Size::new(config::OLED_WIDTH as u32, config::OLED_HEIGHT as u32)
    }
}

impl DrawTarget for OledFramebuffer {
    type Color = BinaryColor;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            if point.x < 0
                || point.y < 0
                || point.x >= config::OLED_WIDTH as i32
                || point.y >= config::OLED_HEIGHT as i32
            {
                continue;
            }

            let lx = point.x as usize;
            let ly = point.y as usize;

            // 90° clockwise rotation: logical (lx, ly) → physical col=ly, row=(63−lx)
            let phys_col = ly;
            let phys_row = (config::OLED_PHYS_ROWS - 1) - lx;
            let page = phys_row / 8;
            let bit = phys_row % 8;
            let index = page * config::OLED_PHYS_COLS + phys_col;
            let mask = 1u8 << bit;

            match color {
                BinaryColor::On => self.buffer[index] |= mask,
                BinaryColor::Off => self.buffer[index] &= !mask,
            }
        }
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;

    #[test]
    fn test_pixel_mapping() {
        let mut fb = OledFramebuffer::new();

        // Logical (0, 0) → phys col 0, row 63 → page 7, bit 7 → buffer[896] = 0x80
        fb.draw_iter([Pixel((0, 0).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[7 * config::OLED_PHYS_COLS], 0x80);

        fb.clear();

        // Logical (0, 1) → phys col 1, row 63 → page 7, bit 7 → buffer[897] = 0x80
        fb.draw_iter([Pixel((0, 1).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[7 * config::OLED_PHYS_COLS + 1], 0x80);

        fb.clear();

        // Logical (1, 0) → phys col 0, row 62 → page 7, bit 6 → buffer[896] = 0x40
        fb.draw_iter([Pixel((1, 0).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[7 * config::OLED_PHYS_COLS], 0x40);
    }

    #[test]
    fn test_all_four_corners() {
        let mut fb = OledFramebuffer::new();

        // Top-left (0, 0) → phys col 0, row 63 → page 7 bit 7 → buf[896]
        fb.draw_iter([Pixel((0, 0).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[7 * config::OLED_PHYS_COLS + 0] & 0x80, 0x80);

        // Bottom-left (0, 127) → phys col 127, row 63 → page 7 bit 7 → buf[1023]
        fb.draw_iter([Pixel((0, 127).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[7 * config::OLED_PHYS_COLS + 127] & 0x80, 0x80);

        // Top-right (63, 0) → phys col 0, row 0 → page 0 bit 0 → buf[0]
        fb.draw_iter([Pixel((63, 0).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[0] & 0x01, 0x01);

        // Bottom-right (63, 127) → phys col 127, row 0 → page 0 bit 0 → buf[127]
        fb.draw_iter([Pixel((63, 127).into(), BinaryColor::On)]).unwrap();
        assert_eq!(fb.buffer()[127] & 0x01, 0x01);
    }

    #[test]
    fn test_out_of_bounds_ignored() {
        let mut fb = OledFramebuffer::new();
        // All out-of-bounds — buffer must remain all zeros.
        fb.draw_iter([
            Pixel((-1, 0).into(), BinaryColor::On),
            Pixel((0, -1).into(), BinaryColor::On),
            Pixel((64, 0).into(), BinaryColor::On),
            Pixel((0, 128).into(), BinaryColor::On),
        ])
        .unwrap();
        assert_eq!(fb.buffer(), &[0u8; config::OLED_BUFFER_SIZE]);
    }

    #[test]
    fn test_pixel_off_clears_bit() {
        let mut fb = OledFramebuffer::new();
        fb.draw_iter([Pixel((0, 0).into(), BinaryColor::On)]).unwrap();
        assert_ne!(fb.buffer()[7 * config::OLED_PHYS_COLS], 0);

        fb.draw_iter([Pixel((0, 0).into(), BinaryColor::Off)]).unwrap();
        assert_eq!(fb.buffer()[7 * config::OLED_PHYS_COLS], 0);
    }

    #[test]
    fn test_clear_zeros_all_bytes() {
        let mut fb = OledFramebuffer::new();
        fb.draw_iter([Pixel((0, 0).into(), BinaryColor::On)]).unwrap();
        fb.clear();
        assert_eq!(fb.buffer(), &[0u8; config::OLED_BUFFER_SIZE]);
    }
}
