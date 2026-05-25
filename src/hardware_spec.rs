//! # 📘 Hardware Command Specification (Virtual Datasheet)
//!
//! This module defines the EXACT byte sequences expected by the hardware.
//! If the datasheet changes or you find a bug in the bit-alignment,
//! you modify this file and the tests will tell you exactly what broke.

/// 🔍 MCP4726 DAC Specification
pub mod mcp4726 {
    /// Address: 0x60 (A0 pin to GND)
    pub const I2C_ADDR: u8 = 0x60;

    /// COMMAND: "Write DAC Register" (Volatile Memory)
    /// Format: [ Command_Byte, Data_High, Data_Low ]
    ///
    /// Command Byte bits (0x40):
    /// - C2=0, C1=1, C0=0 (Write DAC Register)
    /// - VREF=00 (VDD)
    /// - PD=00 (Normal Operation)
    /// - G=0 (Gain 1x)
    pub const CMD_WRITE_DAC: u8 = 0x40;

    /// Derives the high and low data bytes for a 12-bit value.
    /// MCP4726 expects D11..D4 in byte 2, and D3..D0 in the top half of byte 3.
    pub fn pack_bits(code: u16) -> [u8; 3] {
        let val = code & 0x0FFF; // 12-bit clamp
        [
            CMD_WRITE_DAC,
            (val >> 4) as u8,          // Byte 2: D11 D10 D9 D8 D7 D6 D5 D4
            ((val << 4) & 0xF0) as u8, // Byte 3: D3  D2  D1 D0 0  0  0  0
        ]
    }
}

/// 🔍 ADS1015 ADC Specification
pub mod ads1015 {
    /// Address: 0x48 (ADDR pin to GND)
    pub const I2C_ADDR: u8 = 0x48;

    /// Pointer for the Config Register
    pub const REG_CONFIG: u8 = 0x01;
    /// Pointer for the Conversion Register (Reading results)
    pub const REG_CONVERSION: u8 = 0x00;

    /// Derives the config register bits for a specific mux and gain.
    /// [15] OS=1 (Start)
    /// [14:12] MUX
    /// [11:9] PGA (Gain)
    /// [8] MODE=1 (Single-shot)
    /// [7:5] DR=111 (3300 SPS)
    /// [4:0] COMP=00011 (Disabled)
    pub fn build_config(mux: u16, pga: u16) -> [u8; 3] {
        let bits = 0x8000 | mux | pga | 0x0100 | 0x00E0 | 0x0003;
        [REG_CONFIG, (bits >> 8) as u8, (bits & 0xFF) as u8]
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;

    /// 🛠️ DATASHEET VERIFICATION: MCP4726
    /// WHY: Ensure bit-shifting matches the "Write DAC Register" section of the datasheet.
    #[test]
    fn verify_mcp4726_packet() {
        // Value: 0xABC (1010 1011 1100)
        let packet = mcp4726::pack_bits(0xABC);
        assert_eq!(packet[0], 0x40); // Command byte
        assert_eq!(packet[1], 0xAB); // High data
        assert_eq!(packet[2], 0xC0); // Low data (C in high nibble)
    }

    /// 🛠️ DATASHEET VERIFICATION: ADS1015
    /// WHY: Verify the complex bitmask used to start an ADC conversion.
    #[test]
    fn verify_ads1015_config() {
        // Mux: A2 Single-Ended (0x6000)
        // PGA: 4.096V (0x0200)
        let packet = ads1015::build_config(0x6000, 0x0200);
        // Expected bits: 0x8000 | 0x6000 | 0x0200 | 0x0100 | 0x00E0 | 0x0003 = 0xE3E3
        assert_eq!(packet[0], 0x01); // Pointing to config reg
        assert_eq!(packet[1], 0xE3);
        assert_eq!(packet[2], 0xE3);
    }
}
