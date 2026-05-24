use crate::types::DeviceConfig;

#[allow(async_fn_in_trait)]
pub trait ConfigStore {
    async fn load(&mut self) -> DeviceConfig;
    async fn save(&mut self, config: &DeviceConfig) -> Result<(), ()>;
}

pub struct NoopConfigStore;

impl ConfigStore for NoopConfigStore {
    async fn load(&mut self) -> DeviceConfig {
        DeviceConfig::default()
    }
    async fn save(&mut self, _config: &DeviceConfig) -> Result<(), ()> {
        Ok(())
    }
}
