//! # Hardware Command Specification (Virtual Datasheet)
//!
//! This module defines the EXACT byte sequences expected by the hardware.
//! If the datasheet changes or you find a bug in the bit-alignment,
//! you modify this file and the tests will tell you exactly what broke.
//!
//! Production code (power.rs, sensing.rs) calls these helpers directly so
//! any mismatch breaks a real test rather than just a documentation test.

/// MCP4725/4726 DAC Specification
pub mod mcp4726 {
    /// Address: 0x60 (A0 pin to GND)
    pub const I2C_ADDR: u8 = 0x60;

    /// COMMAND: Fast Write (volatile DAC register only, no EEPROM).
    /// Format: 2 bytes sent directly after the I2C address byte.
    ///
    /// Byte 1: [ C1=0 | C0=0 | PD1=0 | PD0=0 | D11 | D10 | D9 | D8 ]
    /// Byte 2: [ D7   | D6   | D5    | D4    | D3  | D2  | D1 | D0  ]
    ///
    /// C1:C0 = 00 selects Fast Write; PD1:PD0 = 00 = Normal Operation.
    pub fn fast_write_bytes(code: u16) -> [u8; 2] {
        let val = code & 0x0FFF;
        // Upper nibble of byte 1 is C1 C0 PD1 PD0 = 0b0000.
        [(val >> 8) as u8, (val & 0xFF) as u8]
    }
}

/// ADS1015 ADC Specification
pub mod ads1015 {
    /// Address: 0x48 (ADDR pin to GND)
    pub const I2C_ADDR: u8 = 0x48;

    /// Pointer for the Config Register
    pub const REG_CONFIG: u8 = 0x01;
    /// Pointer for the Conversion Register (read results)
    pub const REG_CONVERSION: u8 = 0x00;

    /// Builds the 3-byte I2C payload that starts a single-shot conversion.
    ///
    /// Wire format: [REG_CONFIG, config_high, config_low]
    ///
    /// Bit layout (datasheet Table 9):
    /// [15]    OS=1       — start single-shot conversion
    /// [14:12] MUX        — input multiplexer (caller-supplied, pre-shifted)
    /// [11:9]  PGA        — programmable gain (caller-supplied, pre-shifted)
    /// [8]     MODE=1     — single-shot (not continuous)
    /// [7:5]   DR=111     — 3300 SPS (fastest rate, 303 µs/conversion)
    /// [4:2]   COMP=000   — comparator disabled
    /// [1:0]   QUE=11     — comparator disabled / ALERT high-Z
    pub fn build_config(mux: u16, pga: u16) -> [u8; 3] {
        let bits = 0x8000 | mux | pga | 0x0100 | 0x00E0 | 0x0003;
        [REG_CONFIG, (bits >> 8) as u8, (bits & 0xFF) as u8]
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;

    // MCP4725/4726 Fast Write: 2 bytes, C1:C0:PD1:PD0 = 0000 in upper nibble of byte 1.
    #[test]
    fn verify_mcp4726_fast_write() {
        // 0xABC = 0b1010_1011_1100 → byte1=0x0A, byte2=0xBC
        let b = mcp4726::fast_write_bytes(0xABC);
        assert_eq!(b[0], 0x0A); // upper nibble=0000 (C1 C0 PD1 PD0), lower nibble=D11..D8
        assert_eq!(b[1], 0xBC); // D7..D0

        // 12-bit clamp: bits above [11] must be masked away.
        let b_max = mcp4726::fast_write_bytes(0xFFFF);
        assert_eq!(b_max[0], 0x0F);
        assert_eq!(b_max[1], 0xFF);

        // Zero code must produce two zero bytes (minimum DAC output direction).
        let b_zero = mcp4726::fast_write_bytes(0x0000);
        assert_eq!(b_zero[0], 0x00);
        assert_eq!(b_zero[1], 0x00);
    }

    // ADS1015 config: pointer byte + 16-bit config word split into two bytes.
    #[test]
    fn verify_ads1015_config() {
        // MUX=AIN2-GND (0x6000), PGA=±4.096V (0x0200)
        // Expected: 0x8000|0x6000|0x0200|0x0100|0x00E0|0x0003 = 0xE3E3
        let packet = ads1015::build_config(0x6000, 0x0200);
        assert_eq!(packet[0], ads1015::REG_CONFIG); // pointer byte 0x01
        assert_eq!(packet[1], 0xE3);               // config high byte
        assert_eq!(packet[2], 0xE3);               // config low byte
    }

    // Verify the shunt-channel config used in perform_sensing (MUX=AIN0-AIN1, PGA=±0.256V).
    #[test]
    fn verify_ads1015_shunt_config() {
        // 0x8000 | 0x0000 | 0x0A00 | 0x0100 | 0x00E0 | 0x0003 = 0x8BE3
        let packet = ads1015::build_config(0b000u16 << 12, 0b101u16 << 9);
        assert_eq!(packet[0], 0x01);
        assert_eq!(packet[1], 0x8B);
        assert_eq!(packet[2], 0xE3);
    }
}
