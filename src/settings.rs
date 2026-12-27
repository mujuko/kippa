use crate::language::Language;
use crate::power::Options;
use std::io;
use std::ptr::null_mut;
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
const LEGACY_UNLIMITED: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub options: Options,
    pub language: Option<Language>,
    pub enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            options: Options {
                sleep: true,
                display: true,
            },
            language: None,
            enabled: true,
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
        let buffer = self.encode();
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

    fn encode(self) -> [u8; SETTINGS_BYTES] {
        let language = match self.language {
            None => 0,
            Some(Language::Japanese) => 1,
            Some(Language::English) => 2,
        };
        // Preserve the v1 layout so older builds can read newly saved preferences.
        let mut bytes = [0; SETTINGS_BYTES];
        bytes[..6].copy_from_slice(&[
            FORMAT_VERSION,
            self.options.sleep.into(),
            self.options.display.into(),
            LEGACY_UNLIMITED,
            language,
            self.enabled.into(),
        ]);
        bytes
    }

    fn decode(bytes: [u8; SETTINGS_BYTES]) -> io::Result<Self> {
        let [version, sleep, display, period, language, activation, ..] = bytes;
        if version != FORMAT_VERSION || sleep > 1 || display > 1 || period > LEGACY_UNLIMITED {
            return Err(invalid_settings());
        }
        let language = match language {
            0 => None,
            1 => Some(Language::Japanese),
            2 => Some(Language::English),
            _ => return Err(invalid_settings()),
        };
        let enabled = match (activation, period) {
            (0, _) => false,
            (1, LEGACY_UNLIMITED) => true,
            // A legacy timed request must never become an unlimited request.
            (2, 0..LEGACY_UNLIMITED) => false,
            _ => return Err(invalid_settings()),
        };
        Ok(Self {
            options: Options {
                sleep: sleep == 1,
                display: display == 1,
            },
            language,
            enabled,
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
    fn restores_explicit_enabled_and_disabled_settings() -> io::Result<()> {
        let settings = Settings {
            options: Options {
                sleep: false,
                display: true,
            },
            language: Some(Language::English),
            enabled: true,
        };
        assert!(Settings::decode(settings.encode())? == settings);
        let disabled = Settings {
            enabled: false,
            ..settings
        };
        assert!(Settings::decode(disabled.encode())? == disabled);
        Ok(())
    }

    #[test]
    fn loads_v1_1_0_preferences_and_starts_old_timed_requests_disabled() -> io::Result<()> {
        let fixtures = [
            ([1, 1, 0, 0, 2, 2, 210, 4, 0, 0, 0, 0, 0, 0], false),
            ([1, 1, 0, 1, 2, 2, 210, 4, 0, 0, 0, 0, 0, 0], false),
            ([1, 1, 0, 2, 2, 2, 210, 4, 0, 0, 0, 0, 0, 0], false),
            ([1, 1, 0, 3, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0], true),
            ([1, 1, 0, 3, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0], false),
        ];
        for (fixture, expected_enabled) in fixtures {
            let decoded = Settings::decode(fixture)?;
            assert_eq!(decoded.enabled, expected_enabled);
            assert!(decoded.options.sleep);
            assert!(!decoded.options.display);
            assert!(decoded.language == Some(Language::English));
            assert_eq!(
                decoded.encode(),
                [
                    1,
                    1,
                    0,
                    3,
                    2,
                    u8::from(expected_enabled),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0
                ]
            );
        }
        Ok(())
    }
}
