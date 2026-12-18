use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::core::PCWSTR;
use windows_sys::w;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("kippa");

pub fn registered() -> io::Result<bool> {
    let mut size = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        )
    };
    match status {
        ERROR_SUCCESS => Ok(true),
        ERROR_FILE_NOT_FOUND => Ok(false),
        code => Err(io::Error::from_raw_os_error(code as i32)),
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
    if command.len() > 261 {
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
}
