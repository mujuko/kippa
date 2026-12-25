use crate::language::Language;
use crate::power::Options;
use std::io;
use std::ptr::null_mut;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::core::PCWSTR;
use windows_sys::w;

const KEY: PCWSTR = w!("Software\\kippa");
const VALUE: PCWSTR = w!("Settings");
const FORMAT_VERSION: u8 = 1;
const SETTINGS_BYTES: usize = 14;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Period {
    // Settings format v1 uses these codes independently of the menu order.
    HalfHour = 0,
    OneHour = 1,
    TwoHours = 2,
    Unlimited = 3,
}

impl Period {
    pub const ALL: [Self; 4] = [
        Self::HalfHour,
        Self::OneHour,
        Self::TwoHours,
        Self::Unlimited,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::HalfHour => "30m",
            Self::OneHour => "1h",
            Self::TwoHours => "2h",
            Self::Unlimited => "unlimited",
        }
    }

    fn from_settings_code(code: u8) -> io::Result<Self> {
        match code {
            0 => Ok(Self::HalfHour),
            1 => Ok(Self::OneHour),
            2 => Ok(Self::TwoHours),
            3 => Ok(Self::Unlimited),
            _ => Err(invalid_settings()),
        }
    }

    pub fn duration(self) -> Option<Duration> {
        match self {
            Self::HalfHour => Some(Duration::from_secs(30 * 60)),
            Self::OneHour => Some(Duration::from_secs(60 * 60)),
            Self::TwoHours => Some(Duration::from_secs(2 * 60 * 60)),
            Self::Unlimited => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    Disabled,
    Enabled { expires_at: Option<SystemTime> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub options: Options,
    pub period: Period,
    pub language: Option<Language>,
    pub activation: Activation,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            options: Options {
                sleep: true,
                display: true,
            },
            period: Period::Unlimited,
            language: None,
            activation: Activation::Enabled { expires_at: None },
        }
    }
}

impl Settings {
    pub fn load() -> io::Result<Self> {
        let mut buffer = [0_u8; SETTINGS_BYTES];
        let mut size = SETTINGS_BYTES as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                KEY,
                VALUE,
                RRF_RT_REG_BINARY,
                null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(Self::default()),
            ERROR_SUCCESS if size == SETTINGS_BYTES as u32 => Self::decode(buffer),
            ERROR_SUCCESS => Err(invalid_settings()),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }

    pub fn save(self) -> io::Result<()> {
        let buffer = self.encode()?;
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                VALUE,
                REG_BINARY,
                buffer.as_ptr().cast(),
                buffer.len() as u32,
            )
        };
        match status {
            ERROR_SUCCESS => Ok(()),
            code => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }

    fn encode(self) -> io::Result<[u8; SETTINGS_BYTES]> {
        let language = match self.language {
            None => 0,
            Some(Language::Japanese) => 1,
            Some(Language::English) => 2,
        };
        let (activation, expires_at) = match (self.activation, self.period.duration()) {
            (Activation::Disabled, _) => (0, 0),
            (Activation::Enabled { expires_at: None }, None) => (1, 0),
            (
                Activation::Enabled {
                    expires_at: Some(expires_at),
                },
                Some(_),
            ) => {
                let millis = expires_at
                    .duration_since(UNIX_EPOCH)
                    .map_err(io::Error::other)?
                    .as_millis();
                (2, u64::try_from(millis).map_err(io::Error::other)?)
            }
            _ => return Err(invalid_settings()),
        };
        let mut bytes = [0; SETTINGS_BYTES];
        bytes[..6].copy_from_slice(&[
            FORMAT_VERSION,
            self.options.sleep.into(),
            self.options.display.into(),
            self.period as u8,
            language,
            activation,
        ]);
        bytes[6..].copy_from_slice(&expires_at.to_le_bytes());
        Ok(bytes)
    }

    fn decode(bytes: [u8; SETTINGS_BYTES]) -> io::Result<Self> {
        let [
            version,
            sleep,
            display,
            period,
            language,
            activation,
            expires_at @ ..,
        ] = bytes;
        if version != FORMAT_VERSION || sleep > 1 || display > 1 {
            return Err(invalid_settings());
        }
        let period = Period::from_settings_code(period)?;
        let language = match language {
            0 => None,
            1 => Some(Language::Japanese),
            2 => Some(Language::English),
            _ => return Err(invalid_settings()),
        };
        let activation = match (activation, period.duration()) {
            (0, _) => Activation::Disabled,
            (1, None) => Activation::Enabled { expires_at: None },
            (2, Some(_)) => {
                let expires_at = UNIX_EPOCH
                    .checked_add(Duration::from_millis(u64::from_le_bytes(expires_at)))
                    .ok_or_else(invalid_settings)?;
                Activation::Enabled {
                    expires_at: Some(expires_at),
                }
            }
            _ => return Err(invalid_settings()),
        };
        Ok(Self {
            options: Options {
                sleep: sleep == 1,
                display: display == 1,
            },
            period,
            language,
            activation,
        })
    }
}

fn invalid_settings() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid kippa settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_the_selected_settings_and_absolute_expiration() -> io::Result<()> {
        let settings = Settings {
            options: Options {
                sleep: false,
                display: true,
            },
            period: Period::OneHour,
            language: Some(Language::English),
            activation: Activation::Enabled {
                expires_at: Some(UNIX_EPOCH + Duration::from_millis(1_800_000_001_234)),
            },
        };
        assert!(Settings::decode(settings.encode()?)? == settings);
        let disabled = Settings {
            activation: Activation::Disabled,
            ..settings
        };
        assert!(Settings::decode(disabled.encode()?)? == disabled);
        Ok(())
    }

    #[test]
    fn preserves_every_period_in_v1_1_0_settings() -> io::Result<()> {
        let fixtures = [
            (
                Period::HalfHour,
                [1, 1, 0, 0, 2, 2, 210, 4, 0, 0, 0, 0, 0, 0],
            ),
            (
                Period::OneHour,
                [1, 1, 0, 1, 2, 2, 210, 4, 0, 0, 0, 0, 0, 0],
            ),
            (
                Period::TwoHours,
                [1, 1, 0, 2, 2, 2, 210, 4, 0, 0, 0, 0, 0, 0],
            ),
            (
                Period::Unlimited,
                [1, 1, 0, 3, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
        ];
        for (period, fixture) in fixtures {
            let decoded = Settings::decode(fixture)?;
            assert!(decoded.period == period);
            assert_eq!(decoded.encode()?, fixture);
        }
        Ok(())
    }
}
