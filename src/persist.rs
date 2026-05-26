use crate::types::DeviceConfig;
use embedded_storage::nor_flash::ReadNorFlash;
use sequential_storage::map::{StorageItem, StorageItemError};

#[allow(async_fn_in_trait)]
pub trait ConfigStore {
    // Load returns default config if no valid record exists.
    async fn load(&mut self) -> DeviceConfig;
    // Save persists the config and may erase sectors as needed.
    async fn save(&mut self, config: &DeviceConfig) -> Result<(), ()>;
}

/// The real implementation using sequential-storage on top of any NorFlash.
pub struct FlashConfigStore<F: ReadNorFlash> {
    /// Raw flash storage backend (internal SPI flash).
    pub flash: F,
    /// Address range used for sequential storage.
    pub range: core::ops::Range<u32>,
}

const CONFIG_KEY: u8 = 0x42;

#[derive(Debug)]
pub enum PersistError {
    Postcard(postcard::Error),
}

impl StorageItemError for PersistError {
    fn is_buffer_too_small(&self) -> bool {
        false
    }
}

impl From<postcard::Error> for PersistError {
    fn from(e: postcard::Error) -> Self {
        PersistError::Postcard(e)
    }
}

impl StorageItem for DeviceConfig {
    type Key = u8;
    type Error = PersistError;

    fn serialize_into(&self, buffer: &mut [u8]) -> Result<usize, Self::Error> {
        // Postcard gives compact, deterministic binary encoding.
        let res = postcard::to_slice(self, buffer)?;
        Ok(res.len())
    }

    fn deserialize_from(buffer: &[u8]) -> Result<(Self, usize), Self::Error>
    where
        Self: Sized,
    {
        // Returns the object plus how many bytes were consumed.
        let (cfg, remaining) = postcard::take_from_bytes::<DeviceConfig>(buffer)?;
        let consumed = buffer.len() - remaining.len();
        Ok((cfg, consumed))
    }

    fn key(&self) -> Self::Key {
        // Single-key storage: always overwrite the latest config entry.
        CONFIG_KEY
    }
}

impl<F: ReadNorFlash + embedded_storage::nor_flash::NorFlash> ConfigStore for FlashConfigStore<F> {
    async fn load(&mut self) -> DeviceConfig {
        // If no config exists or the storage is corrupt, fall back to defaults.
        match sequential_storage::map::fetch_item::<DeviceConfig, _>(
            &mut self.flash,
            self.range.clone(),
            CONFIG_KEY,
        ) {
            Ok(Some(cfg)) => cfg,
            _ => DeviceConfig::default(),
        }
    }

    async fn save(&mut self, config: &DeviceConfig) -> Result<(), ()> {
        // Sequential storage appends entries and erases when a sector fills up.
        sequential_storage::map::store_item::<DeviceConfig, _, 4096>(
            &mut self.flash,
            self.range.clone(),
            config.clone(),
        )
        .map_err(|_| ())
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::types::CoilMaterial;
    use core::convert::Infallible;

    struct MemFlash {
        data: [u8; 16384],
    }

    impl embedded_storage::nor_flash::ErrorType for MemFlash {
        type Error = Infallible;
    }

    impl ReadNorFlash for MemFlash {
        const READ_SIZE: usize = 1;
        fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
            let offset = offset as usize;
            bytes.copy_from_slice(&self.data[offset..offset + bytes.len()]);
            Ok(())
        }
        fn capacity(&self) -> usize {
            self.data.len()
        }
    }

    impl embedded_storage::nor_flash::NorFlash for MemFlash {
        const WRITE_SIZE: usize = 1;
        const ERASE_SIZE: usize = 4096;

        fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
            let offset = offset as usize;
            for (i, &b) in bytes.iter().enumerate() {
                self.data[offset + i] &= b;
            }
            Ok(())
        }
        fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
            self.data[from as usize..to as usize].fill(0xFF);
            Ok(())
        }
    }

    #[pollster::test]
    async fn test_flash_save_load() {
        let flash = MemFlash {
            data: [0xFF; 16384],
        };
        let mut store = FlashConfigStore {
            flash,
            range: 0..8192,
        };

        let mut config = DeviceConfig::default();
        config.target_watts = 45.5;
        config.material = CoilMaterial::SS316L;

        store.save(&config).await.expect("Save failed");
        let loaded = store.load().await;

        assert_eq!(loaded.target_watts, 45.5);
        assert_eq!(loaded.material, CoilMaterial::SS316L);
    }

    #[pollster::test]
    async fn test_flash_wear_leveling() {
        let flash = MemFlash {
            data: [0xFF; 16384],
        };
        let mut store = FlashConfigStore {
            flash,
            range: 0..8192,
        };

        for i in 1..4 {
            let mut config = DeviceConfig::default();
            config.target_watts = i as f32;
            store.save(&config).await.unwrap();
        }

        let loaded = store.load().await;
        assert_eq!(loaded.target_watts, 3.0);
    }

    #[pollster::test]
    async fn test_flash_full_rotation_torture() {
        let flash = MemFlash {
            data: [0xFF; 16384],
        };
        let mut store = FlashConfigStore {
            flash,
            range: 0..8192,
        };

        // Save 300 times to force multiple erasures.
        for i in 1..301 {
            let mut config = DeviceConfig::default();
            config.target_watts = i as f32;
            let _ = store.save(&config).await;
        }

        let loaded = store.load().await;
        assert_eq!(loaded.target_watts, 300.0);
    }
}
