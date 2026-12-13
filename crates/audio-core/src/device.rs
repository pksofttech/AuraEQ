use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub description: String,
    pub is_default: bool,
    pub channels: u32,
    pub sample_rate: u32,
    pub is_aura_virtual_sink: bool,
}

impl AudioDevice {
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            is_default: false,
            channels: 2,
            sample_rate: 48_000,
            is_aura_virtual_sink: false,
        }
    }
}
