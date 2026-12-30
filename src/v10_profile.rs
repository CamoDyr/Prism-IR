//! Prism-IR v1.0 profile identifiers and compatibility gates.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Profile {
    #[default]
    V09,
    V10,
    SwGb,
}

impl Profile {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "v09" => Some(Self::V09),
            "v10" => Some(Self::V10),
            "sw-gb" => Some(Self::SwGb),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::V09 => "v09",
            Self::V10 => "v10",
            Self::SwGb => "sw-gb",
        }
    }

    pub fn is_v09(self) -> bool {
        matches!(self, Self::V09)
    }

    pub fn is_sw_gb(self) -> bool {
        matches!(self, Self::SwGb)
    }
}

pub const MAX_ARRAY_LEN: usize = 1024;
pub const MAX_BYTES_CAP: usize = 1_048_576;
pub const SW_GB_STACK_BYTES: usize = 65_536;
