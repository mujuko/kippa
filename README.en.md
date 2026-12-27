# kippa

[日本語](README.md)

kippa is a Windows notification area app that prevents automatic sleep or display timeout.

## Download

Download and extract the Windows x64 ZIP, then run `kippa.exe`. The release notes list the features and changes included in that download. [Latest release and notes](https://github.com/mujuko/kippa/releases/latest)

## Build and run

On Windows x64, install the latest stable Rust toolchain for `x86_64-pc-windows-msvc`, the MSVC build tools, and a Windows SDK. Run these commands from the repository root.

```powershell
cargo build --release --locked
.\target\release\kippa.exe
```

Click the monitor icon in the notification area. If the icon is hidden, open the overflow area.

## Usage

These instructions apply to builds from this branch.

1. Open **Settings** and select **Prevent automatic sleep**, **Keep the display on**, or both. Enable both to keep the PC awake with its screen on.
2. Select **Enable** or **Disable** to control the power request. The icon turns green when the request is active.

Both power requests are active on first launch. On later launches, kippa restores the previous activation state, power options, and display language.

If a timed request was active in an older version, kippa starts with the request disabled after an update. Your power options and display language carry over.

kippa initially uses Japanese when the Windows display language is Japanese and English otherwise. Select **日本語** or **English** under **言語 / Language** to change it.

If kippa cannot read the saved settings, it starts inactive. To save your current preferences in their place, select **Settings → Replace saved settings**.

The notification area menu shows **Settings (not saved)** when preferences have not been saved. After resolving a write error, select **Retry saving settings**.

Select **Disable** or uncheck both power options to release the request and save the disabled state. **Exit** releases the current request and closes kippa.

kippa restores active requests on user resume notifications after traditional sleep (S3) or hibernation (S4), such as when you wake the PC with the power button or use its physical console after an unattended wake.

### Start at login

Before enabling automatic startup, place `kippa.exe` in a permanent local folder you control.

Enable **Settings → Register to start at login** to add kippa to startup for your Windows account. Registration is off by default and can be set independently of power requests.

The check mark in kippa shows the registration state. To launch it at login, make sure kippa is also enabled under **Windows Settings → Apps → Startup**.

If you move `kippa.exe` or extract an update to another folder, exit kippa and start it from the new location. Select **Settings → Update start-at-login path** to register the new location.

## Windows power management

kippa runs with standard user privileges and uses the Windows `PowerSetRequest` API. Windows handles manual sleep, manual locking, and organization lock policies. Windows may end some power requests on battery-powered Modern Standby devices. [Microsoft Learn](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-powersetrequest)

To inspect active power requests, run `powercfg /requests` from an administrator terminal.

## License

[MIT License](LICENSE)
