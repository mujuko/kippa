use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::core::PCWSTR;
use windows_sys::w;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("kippa");
const MAX_COMMAND_UNITS: usize = 261; // 260 characters plus the terminating NUL.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    Disabled,
    Current,
    Elsewhere,
}

pub fn registered() -> io::Result<Registration> {
    let mut command = [0u16; MAX_COMMAND_UNITS];
    let mut size = std::mem::size_of_val(&command) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            null_mut(),
            command.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        ERROR_SUCCESS => {
            let units = size as usize / size_of::<u16>();
            let current = std::env::current_exe()?;
            Ok(registration_for_command(
                &command[..units],
                current.as_os_str(),
            ))
        }
        ERROR_FILE_NOT_FOUND => Ok(Registration::Disabled),
        ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Ok(Registration::Elsewhere),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn registration_for_command(command: &[u16], executable: &OsStr) -> Registration {
    match run_command(executable) {
        Ok(current) if current == command => Registration::Current,
        _ => Registration::Elsewhere,
    }
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    let status = if enabled {
        let executable = std::env::current_exe()?;
        let command = run_command(executable.as_os_str())?;
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                VALUE,
                REG_SZ,
                command.as_ptr().cast(),
                std::mem::size_of_val(command.as_slice()) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE) }
    };
    if status == ERROR_SUCCESS || (!enabled && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

fn run_command(executable: &OsStr) -> io::Result<Vec<u16>> {
    // Quote the executable so Windows handles install paths containing spaces.
    let quote = u16::from(b'"');
    let command: Vec<_> = std::iter::once(quote)
        .chain(executable.encode_wide())
        .chain([quote, 0])
        .collect();
    if command.len() > MAX_COMMAND_UNITS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The executable path exceeds the Windows startup command limit",
        ));
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_a_unicode_executable_path_with_spaces() -> io::Result<()> {
        let path = r"C:\Program Files\日本語\kippa.exe";
        let expected = format!("\"{path}\"\0");
        assert_eq!(
            run_command(OsStr::new(path))?,
            expected.encode_utf16().collect::<Vec<_>>()
        );
        Ok(())
    }

    #[test]
    fn identifies_a_registration_from_an_older_installation() -> io::Result<()> {
        let old = OsStr::new(r"C:\kippa v1.0\kippa.exe");
        let current = OsStr::new(r"C:\kippa v1.1\kippa.exe");
        let old_command = run_command(old)?;
        assert!(registration_for_command(&old_command, current) == Registration::Elsewhere);
        let updated_command = run_command(current)?;
        assert!(registration_for_command(&updated_command, current) == Registration::Current);
        Ok(())
    }
}
