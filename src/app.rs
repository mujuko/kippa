use crate::language::Language;
use crate::power::{Options, Request};
use crate::settings::{Activation, Period, Settings};
use crate::startup::{self, Registration};
use std::collections::HashMap;
use std::error::Error;
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Instant, SystemTime};
use tray_icon::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EndMenu, GetMessageW, KillTimer, MB_ICONERROR, MB_OK, MSG, MessageBoxW,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PostQuitMessage,
    PostThreadMessageW, RegisterWindowMessageW, SetTimer, TranslateMessage, WM_APP, WM_ENDSESSION,
    WM_NCDESTROY, WM_POWERBROADCAST, WM_TIMECHANGE,
};
use windows_sys::w;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MENU_EVENT: u32 = WM_APP;
const SESSION_TIMER: u32 = WM_APP + 1;
const POWER_EVENT: u32 = WM_APP + 2;
const REFRESH_TRAY: u32 = WM_APP + 3;
const TIMER_ID: usize = 0x4B49;
const SUBCLASS_ID: usize = 1;

struct Session {
    request: Request,
    deadline: Option<Instant>,
}

#[derive(Clone, Copy)]
enum MenuCommand {
    Toggle,
    RetryRestore,
    SetSleep,
    SetDisplay,
    SetStartup,
    UpdateStartup,
    SetPeriod(Period),
    SetLanguage(Language),
    SaveSettings,
    Exit,
}

fn bind_command<T: IsMenuItem>(
    commands: &mut HashMap<MenuId, MenuCommand>,
    item: T,
    command: MenuCommand,
) -> T {
    commands.insert(item.id().clone(), command);
    item
}

struct App {
    session: Option<Session>,
    restore_failed: bool,
    tray: TrayIcon,
    menu: Menu,
    toggle: MenuItem,
    retry_restore: MenuItem,
    sleep: CheckMenuItem,
    display: CheckMenuItem,
    startup: CheckMenuItem,
    update_startup: Option<MenuItem>,
    periods: [CheckMenuItem; Period::ALL.len()],
    period_menu: Submenu,
    settings_menu: Submenu,
    japanese: CheckMenuItem,
    english: CheckMenuItem,
    save_settings_item: MenuItem,
    exit: MenuItem,
    menu_commands: HashMap<MenuId, MenuCommand>,
    settings: Settings,
    saved_settings: Option<Settings>,
    settings_save_failed: bool,
    startup_registration: Option<Registration>,
    language: Language,
}

impl App {
    fn new(
        saved_settings: Option<Settings>,
        system_language: Language,
        startup_registration: Option<Registration>,
    ) -> Result<Self> {
        let settings = saved_settings.unwrap_or_else(|| Settings {
            activation: Activation::Disabled,
            ..Settings::default()
        });
        let language = settings.language.unwrap_or(system_language);
        let text = language.text();
        let mut menu_commands = HashMap::new();
        let toggle = bind_command(
            &mut menu_commands,
            MenuItem::new(text.enable, true, None),
            MenuCommand::Toggle,
        );
        let retry_restore = bind_command(
            &mut menu_commands,
            MenuItem::new(text.retry_restore, true, None),
            MenuCommand::RetryRestore,
        );
        let sleep = bind_command(
            &mut menu_commands,
            CheckMenuItem::new(text.prevent_sleep, true, settings.options.sleep, None),
            MenuCommand::SetSleep,
        );
        let display = bind_command(
            &mut menu_commands,
            CheckMenuItem::new(text.keep_display_on, true, settings.options.display, None),
            MenuCommand::SetDisplay,
        );
        let startup = bind_command(
            &mut menu_commands,
            CheckMenuItem::new(
                text.start_at_login,
                startup_registration.is_some(),
                matches!(
                    startup_registration,
                    Some(Registration::Current | Registration::Elsewhere)
                ),
                None,
            ),
            MenuCommand::SetStartup,
        );
        let periods = Period::ALL.map(|period| {
            bind_command(
                &mut menu_commands,
                CheckMenuItem::new(
                    text.period_label(period),
                    true,
                    period == settings.period,
                    None,
                ),
                MenuCommand::SetPeriod(period),
            )
        });
        let period_menu = Submenu::new(text.duration, true);
        for period in &periods {
            period_menu.append(period)?;
        }
        let settings_menu =
            Submenu::with_items(text.settings, true, &[&sleep, &display, &startup])?;
        let update_startup = if startup_registration == Some(Registration::Elsewhere) {
            let item = bind_command(
                &mut menu_commands,
                MenuItem::new(text.update_startup, true, None),
                MenuCommand::UpdateStartup,
            );
            settings_menu.append(&item)?;
            Some(item)
        } else {
            None
        };
        let save_settings_item = bind_command(
            &mut menu_commands,
            MenuItem::new(text.retry_save_settings, true, None),
            MenuCommand::SaveSettings,
        );
        let japanese = bind_command(
            &mut menu_commands,
            CheckMenuItem::new("日本語", true, language == Language::Japanese, None),
            MenuCommand::SetLanguage(Language::Japanese),
        );
        let english = bind_command(
            &mut menu_commands,
            CheckMenuItem::new("English", true, language == Language::English, None),
            MenuCommand::SetLanguage(Language::English),
        );
        let languages = Submenu::with_items("言語 / Language", true, &[&japanese, &english])?;
        let exit = bind_command(
            &mut menu_commands,
            MenuItem::new(text.exit, true, None),
            MenuCommand::Exit,
        );
        let menu = Menu::with_items(&[
            &toggle,
            &PredefinedMenuItem::separator(),
            &period_menu,
            &settings_menu,
            &languages,
            &PredefinedMenuItem::separator(),
            &exit,
        ])?;
        let tray = TrayIconBuilder::new()
            .with_icon(tray_icon(false)?)
            .with_tooltip(language.tooltip(false, None))
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(true)
            .build()?;
        Ok(Self {
            session: None,
            restore_failed: false,
            tray,
            menu,
            toggle,
            retry_restore,
            sleep,
            display,
            startup,
            update_startup,
            periods,
            period_menu,
            settings_menu,
            settings,
            saved_settings,
            settings_save_failed: false,
            japanese,
            english,
            save_settings_item,
            exit,
            menu_commands,
            startup_registration,
            language,
        })
    }

    fn handle_menu(&mut self, command: MenuCommand) -> Result<()> {
        let expired = self.expire_if_due();
        match command {
            // A queued disable can arrive just after expiry.
            MenuCommand::Toggle if expired => {}
            MenuCommand::Toggle if self.session.is_some() || self.restore_failed => self.stop(),
            MenuCommand::Toggle if self.settings.options.any() => {
                let expires_at = self
                    .settings
                    .period
                    .duration()
                    .map(|duration| SystemTime::now() + duration);
                self.start(expires_at)?;
            }
            MenuCommand::Toggle => {}
            MenuCommand::RetryRestore if self.restore_failed => self.restore()?,
            MenuCommand::RetryRestore => {}
            MenuCommand::SetSleep => self.set_options(Options {
                sleep: self.sleep.is_checked(),
                ..self.settings.options
            })?,
            MenuCommand::SetDisplay => self.set_options(Options {
                display: self.display.is_checked(),
                ..self.settings.options
            })?,
            MenuCommand::SetStartup | MenuCommand::UpdateStartup
                if self.startup_registration.is_some() =>
            {
                let enabled =
                    matches!(command, MenuCommand::UpdateStartup) || self.startup.is_checked();
                self.set_startup(enabled, startup::set_enabled)?;
            }
            MenuCommand::SetStartup | MenuCommand::UpdateStartup => {}
            MenuCommand::SetLanguage(language) => self.set_language(language)?,
            MenuCommand::SetPeriod(period) => self.set_period(period)?,
            MenuCommand::SaveSettings => self.save_changed_settings(true),
            MenuCommand::Exit => unsafe { PostQuitMessage(0) },
        }
        Ok(())
    }

    fn restore(&mut self) -> io::Result<()> {
        self.restore_with(Self::start)
    }

    fn restore_with(
        &mut self,
        start: impl FnOnce(&mut Self, Option<SystemTime>) -> io::Result<()>,
    ) -> io::Result<()> {
        if let Activation::Enabled { expires_at } = self.settings.activation {
            let result = start(self, expires_at);
            self.restore_failed = result.is_err();
            return result;
        }
        Ok(())
    }

    fn start(&mut self, expires_at: Option<SystemTime>) -> io::Result<()> {
        if !self.settings.options.any() {
            self.stop();
            return Ok(());
        }
        let deadline = if let Some(expires_at) = expires_at {
            let remaining = expires_at
                .duration_since(SystemTime::now())
                .unwrap_or_default();
            if remaining.is_zero() {
                self.stop();
                return Ok(());
            }
            let duration = self.settings.period.duration().unwrap_or(remaining);
            Some(Instant::now() + remaining.min(duration))
        } else {
            None
        };
        let request = Request::new(self.settings.options, self.language.text().power_reason)?;
        arm_timer(self.tray.window_handle(), deadline)?;
        self.session = Some(Session { request, deadline });
        self.settings.activation = Activation::Enabled { expires_at };
        Ok(())
    }

    fn stop(&mut self) {
        self.release_session();
        self.restore_failed = false;
        self.settings.activation = Activation::Disabled;
    }

    fn release_session(&mut self) {
        self.session = None;
        unsafe { KillTimer(self.tray.window_handle(), TIMER_ID) };
    }

    fn on_power_event(&mut self, event: u32) -> io::Result<()> {
        match event {
            // Automatic wake can be unattended. Wait for Windows to report user activity.
            PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC => self.release_session(),
            PBT_APMRESUMESUSPEND => {
                self.release_session();
                self.restore()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn set_period(&mut self, period: Period) -> io::Result<()> {
        if let Activation::Enabled { .. } = self.settings.activation {
            let duration = period.duration();
            if let Some(session) = &mut self.session {
                let deadline = duration.map(|duration| Instant::now() + duration);
                arm_timer(self.tray.window_handle(), deadline)?;
                session.deadline = deadline;
            }
            self.settings.activation = Activation::Enabled {
                expires_at: duration.map(|duration| SystemTime::now() + duration),
            };
        }
        self.settings.period = period;
        Ok(())
    }

    fn set_options(&mut self, options: Options) -> Result<()> {
        if !options.any() {
            self.stop();
        } else if let Some(session) = &mut self.session {
            // Acquire the new requests before releasing the previous ones.
            session.request = Request::new(options, self.language.text().power_reason)?;
        }
        self.settings.options = options;
        Ok(())
    }

    fn set_language(&mut self, language: Language) -> io::Result<()> {
        if language != self.language {
            if let Some(session) = &mut self.session {
                session.request =
                    Request::new(self.settings.options, language.text().power_reason)?;
            }
            self.language = language;
        }
        self.settings.language = Some(language);
        Ok(())
    }

    fn set_startup(
        &mut self,
        enabled: bool,
        register: impl FnOnce(bool) -> io::Result<()>,
    ) -> io::Result<()> {
        register(enabled)?;
        self.startup_registration = Some(if enabled {
            Registration::Current
        } else {
            Registration::Disabled
        });
        Ok(())
    }

    fn expire_if_due(&mut self) -> bool {
        let deadline = self.session.as_ref().and_then(|session| session.deadline);
        if deadline.is_some_and(|deadline| deadline <= Instant::now()) {
            self.stop();
            return true;
        }
        false
    }

    fn persist_settings(
        &mut self,
        user_requested: bool,
        write: impl FnOnce(Settings) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.saved_settings == Some(self.settings) {
            self.settings_save_failed = false;
            return Ok(());
        }
        if !user_requested && (self.saved_settings.is_none() || self.settings_save_failed) {
            return Ok(());
        }
        let result = write(self.settings);
        self.settings_save_failed = result.is_err();
        result?;
        self.saved_settings = Some(self.settings);
        Ok(())
    }

    fn save_changed_settings(&mut self, user_requested: bool) {
        if let Err(error) = self.persist_settings(user_requested, Settings::save) {
            report_settings_save_error(self.language.text().settings_save_error, error);
        }
    }

    fn on_timer(&mut self) -> io::Result<()> {
        self.expire_if_due();
        if let Some(deadline) = self.session.as_ref().and_then(|session| session.deadline) {
            // A queued timer message from a previous period may arrive after rearming.
            if let Err(error) = arm_timer(self.tray.window_handle(), Some(deadline)) {
                self.stop();
                return Err(error);
            }
        }
        Ok(())
    }

    fn refresh_menu_labels(&self) {
        let text = self.language.text();
        self.toggle
            .set_text(if self.session.is_some() || self.restore_failed {
                text.disable
            } else {
                text.enable
            });
        self.retry_restore.set_text(text.retry_restore);
        self.sleep.set_text(text.prevent_sleep);
        self.display.set_text(text.keep_display_on);
        let startup_elsewhere = self.startup_registration == Some(Registration::Elsewhere);
        self.startup.set_text(if startup_elsewhere {
            text.startup_elsewhere
        } else {
            text.start_at_login
        });
        if let Some(item) = &self.update_startup {
            item.set_text(text.update_startup);
            item.set_enabled(startup_elsewhere);
        }
        self.period_menu.set_text(text.duration);
        let settings_unsaved = self.saved_settings != Some(self.settings);
        self.settings_menu.set_text(if settings_unsaved {
            text.settings_unsaved
        } else {
            text.settings
        });
        self.exit.set_text(text.exit);
        self.toggle.set_enabled(self.settings.options.any());
        self.sleep.set_checked(self.settings.options.sleep);
        self.display.set_checked(self.settings.options.display);
        self.startup.set_checked(matches!(
            self.startup_registration,
            Some(Registration::Current | Registration::Elsewhere)
        ));
        self.save_settings_item
            .set_text(if self.saved_settings.is_none() {
                text.replace_saved_settings
            } else {
                text.retry_save_settings
            });
        self.save_settings_item.set_enabled(settings_unsaved);
        for (period, item) in Period::ALL.into_iter().zip(&self.periods) {
            item.set_text(text.period_label(period));
            item.set_checked(period == self.settings.period);
        }
        self.japanese
            .set_checked(self.language == Language::Japanese);
        self.english.set_checked(self.language == Language::English);
    }

    fn refresh_menu(&self) -> Result<()> {
        self.refresh_menu_labels();
        let retry_visible = self
            .menu
            .items()
            .iter()
            .any(|item| item.id() == self.retry_restore.id());
        match (retry_visible, self.restore_failed) {
            (false, true) => self.menu.insert(&self.retry_restore, 1)?,
            (true, false) => self.menu.remove(&self.retry_restore)?,
            _ => {}
        }
        let settings_unsaved = self.saved_settings != Some(self.settings);
        let save_visible = self
            .settings_menu
            .items()
            .iter()
            .any(|item| item.id() == self.save_settings_item.id());
        match (save_visible, settings_unsaved) {
            (false, true) => self.settings_menu.append(&self.save_settings_item)?,
            (true, false) => self.settings_menu.remove(&self.save_settings_item)?,
            _ => {}
        }
        // Explorer may not be ready at login. Refresh again after TaskbarCreated.
        let _ = self.tray.set_tooltip(Some(self.tooltip()));
        let _ = self.tray.set_icon(Some(tray_icon(self.session.is_some())?));
        Ok(())
    }

    fn tooltip(&self) -> String {
        let mut tooltip = if self.restore_failed {
            format!("kippa — {}", self.language.text().restore_failed)
        } else {
            // Display the wall-clock end time of the running monotonic timer.
            let expires_at = self
                .session
                .as_ref()
                .and_then(|session| session.deadline)
                .map(|deadline| {
                    SystemTime::now() + deadline.saturating_duration_since(Instant::now())
                });
            self.language.tooltip(self.session.is_some(), expires_at)
        };
        if self.saved_settings != Some(self.settings) {
            tooltip.push_str(" · ");
            tooltip.push_str(self.language.text().settings_unsaved);
        }
        tooltip
    }
}

pub fn run(language: &mut Language) -> Result<()> {
    let Some(_instance) = single_instance()? else {
        return Ok(());
    };
    // The native menu handles clicks. Discard the unused pointer events.
    TrayIconEvent::set_event_handler(Some(|_| {}));
    let loaded_settings = Settings::load();
    let registered = startup::registered();
    let mut app = App::new(
        loaded_settings.as_ref().ok().copied(),
        *language,
        registered.as_ref().ok().copied(),
    )?;
    *language = app.language;
    if let Err(error) = loaded_settings {
        report_error(app.language.text().settings_load_error, error);
    }
    if let Err(error) = registered {
        report_error(app.language.text().startup_query_error, error);
    }
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if taskbar_created == 0
        || unsafe {
            SetWindowSubclass(
                app.tray.window_handle(),
                Some(tray_window),
                SUBCLASS_ID,
                taskbar_created as usize,
            )
        } == 0
    {
        return Err(language.text().event_registration_error.into());
    }
    let ui_thread = unsafe { GetCurrentThreadId() };
    let (send, receive) = mpsc::channel::<MenuEvent>();
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if send.send(event).is_ok() {
            unsafe { PostThreadMessageW(ui_thread, MENU_EVENT, 0, 0) };
        }
    })));

    if let Err(error) = app.restore() {
        // Keep the user's activation preference so the next launch can retry.
        report_error(app.language.text().power_update_error, error);
    }
    app.save_changed_settings(false);
    app.refresh_menu()?;

    loop {
        let mut msg = MSG::default();
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            -1 => return Err(io::Error::last_os_error().into()),
            0 => break,
            _ => {}
        }
        let text = app.language.text();
        let (result, error_message) = match msg.message {
            MENU_EVENT if msg.hwnd.is_null() => {
                let Ok(event) = receive.try_recv() else {
                    continue;
                };
                let Some(&command) = app.menu_commands.get(event.id()) else {
                    debug_assert!(false, "unbound tray menu item: {:?}", event.id());
                    continue;
                };
                let error_message = match command {
                    MenuCommand::SetStartup | MenuCommand::UpdateStartup => {
                        text.startup_update_error
                    }
                    _ => text.power_update_error,
                };
                (app.handle_menu(command), error_message)
            }
            SESSION_TIMER if msg.hwnd.is_null() => {
                (app.on_timer().map_err(Into::into), text.power_update_error)
            }
            POWER_EVENT if msg.hwnd.is_null() => (
                app.on_power_event(msg.wParam as u32).map_err(Into::into),
                text.power_update_error,
            ),
            REFRESH_TRAY if msg.hwnd.is_null() => {
                app.refresh_menu()?;
                continue;
            }
            _ => {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                continue;
            }
        };
        app.save_changed_settings(false);
        *language = app.language;
        app.refresh_menu()?;
        if let Err(error) = result {
            report_error(error_message, error);
        }
    }
    Ok(())
}

fn single_instance() -> io::Result<Option<OwnedHandle>> {
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, w!("Local\\kippa.NotificationArea")) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    Ok((!already_running).then_some(handle))
}

fn arm_timer(hwnd: HWND, deadline: Option<Instant>) -> io::Result<()> {
    if let Some(deadline) = deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let millis = remaining.as_millis().max(1) as u32;
        if unsafe { SetTimer(hwnd, TIMER_ID, millis, Some(session_timer)) } == 0 {
            return Err(io::Error::last_os_error());
        }
    } else {
        unsafe { KillTimer(hwnd, TIMER_ID) };
    }
    Ok(())
}

unsafe extern "system" fn session_timer(hwnd: HWND, _: u32, timer: usize, _: u32) {
    unsafe {
        KillTimer(hwnd, timer);
        PostThreadMessageW(GetCurrentThreadId(), SESSION_TIMER, 0, 0);
        // Return to the main loop even when the tray menu is open.
        EndMenu();
    }
}

unsafe extern "system" fn tray_window(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    taskbar_created: usize,
) -> LRESULT {
    match message {
        WM_POWERBROADCAST
            if matches!(
                wparam as u32,
                PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND
            ) =>
        unsafe {
            PostThreadMessageW(GetCurrentThreadId(), POWER_EVENT, wparam, 0);
            EndMenu();
        },
        WM_ENDSESSION if wparam != 0 => unsafe {
            PostQuitMessage(0);
            EndMenu();
        },
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(hwnd, Some(tray_window), SUBCLASS_ID);
        },
        WM_TIMECHANGE => unsafe {
            PostThreadMessageW(GetCurrentThreadId(), REFRESH_TRAY, 0, 0);
            return 0;
        },
        message if message as usize == taskbar_created => unsafe {
            PostThreadMessageW(GetCurrentThreadId(), REFRESH_TRAY, 0, 0);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn tray_icon(active: bool) -> Result<Icon> {
    let background = if active {
        [0, 109, 85, 255]
    } else {
        [73, 85, 105, 255]
    };
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let screen = (3..=12).contains(&x) && (4..=10).contains(&y);
            let outline = screen && (x == 3 || x == 12 || y == 4 || y == 10);
            let stand = (7..=8).contains(&x) && y == 11 || (5..=10).contains(&x) && y == 12;
            let mark = active && matches!((x, y), (5, 7) | (6, 8) | (7, 8) | (8, 7) | (9, 6));
            let corner = (x == 0 || x == 15) && (y == 0 || y == 15);
            pixels.extend(if outline || stand || mark {
                [255; 4]
            } else if corner {
                [0; 4]
            } else {
                background
            });
        }
    }
    Ok(Icon::from_rgba(pixels, 16, 16)?)
}

pub fn show_error(message: &str) {
    let message = message.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            w!("kippa"),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn report_error(message: &str, error: impl std::fmt::Display) {
    let message = format!("{message}\n{error}");
    // Keep the tray's message loop and session timer running while the dialog is open.
    std::thread::spawn(move || show_error(&message));
}

fn report_settings_save_error(message: &str, error: io::Error) {
    static DIALOG_OPEN: AtomicBool = AtomicBool::new(false);
    if DIALOG_OPEN.swap(true, Ordering::Relaxed) {
        return;
    }
    let message = format!("{message}\n{error}");
    std::thread::spawn(move || {
        show_error(&message);
        DIALOG_OPEN.store(false, Ordering::Relaxed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use MenuCommand::*;
    use std::time::{Duration, UNIX_EPOCH};
    use windows_sys::Win32::UI::WindowsAndMessaging::{PM_REMOVE, PeekMessageW, SendMessageW};
    const STARTUP_OFF: Option<Registration> = Some(Registration::Disabled);

    #[test]
    fn changing_language_translates_the_menu_and_preserves_the_active_period() -> Result<()> {
        let settings = Settings {
            activation: Activation::Disabled,
            ..Settings::default()
        };
        let mut app = App::new(Some(settings), Language::Japanese, STARTUP_OFF)?;
        assert_eq!(app.toggle.text(), "有効にする");
        app.handle_menu(SetPeriod(Period::TwoHours))?;
        app.handle_menu(Toggle)?;
        let deadline = app.session.as_ref().unwrap().deadline;

        app.handle_menu(SetLanguage(Language::English))?;
        app.refresh_menu_labels();
        assert_eq!(app.toggle.text(), "Disable");
        assert_eq!(app.period_menu.text(), "Duration");
        let two_hours = Period::ALL
            .into_iter()
            .position(|period| period == Period::TwoHours)
            .unwrap();
        assert_eq!(app.periods[two_hours].text(), "2 hours");
        assert!(app.periods[two_hours].is_checked());
        assert!(app.english.is_checked());
        assert!(!app.japanese.is_checked());
        assert!(app.tooltip().starts_with("kippa — Active (until "));
        assert_eq!(app.session.as_ref().unwrap().deadline, deadline);

        app.handle_menu(SetLanguage(Language::Japanese))?;
        app.refresh_menu_labels();
        assert_eq!(app.toggle.text(), "無効にする");
        assert!(app.tooltip().starts_with("kippa — 有効（"));
        assert!(app.tooltip().contains("まで）"));
        assert!(app.japanese.is_checked());
        assert_eq!(app.session.as_ref().unwrap().deadline, deadline);
        Ok(())
    }

    #[test]
    fn native_timer_ends_the_session_after_changing_its_period() -> Result<()> {
        let settings = Settings {
            activation: Activation::Disabled,
            period: Period::HalfHour,
            options: Options {
                sleep: true,
                display: false,
            },
            ..Settings::default()
        };
        let mut app = App::new(Some(settings), Language::Japanese, STARTUP_OFF)?;
        assert!(app.session.is_none());
        app.handle_menu(Toggle)?;
        assert!(app.session.as_ref().unwrap().deadline.is_some());

        app.handle_menu(SetPeriod(Period::Unlimited))?;
        app.on_timer()?;
        assert!(app.session.as_ref().unwrap().deadline.is_none());

        app.display.set_checked(true);
        app.handle_menu(SetDisplay)?;
        app.sleep.set_checked(false);
        app.handle_menu(SetSleep)?;
        assert!(app.session.is_some());

        app.handle_menu(SetPeriod(Period::OneHour))?;
        assert!(app.settings.period == Period::OneHour);
        assert!(app.session.as_ref().unwrap().deadline.is_some());
        app.start(Some(SystemTime::now() + Duration::from_millis(250)))?;
        assert!(app.session.is_some());

        let limit = Instant::now() + Duration::from_secs(3);
        while app.session.is_some() && Instant::now() < limit {
            let mut message = MSG::default();
            if unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                std::thread::sleep(Duration::from_millis(5));
            } else if message.message == SESSION_TIMER && message.hwnd.is_null() {
                app.on_timer()?;
            } else {
                unsafe { DispatchMessageW(&message) };
            }
        }
        assert!(
            app.session.is_none(),
            "the timer did not release the request"
        );
        assert!(app.settings.activation == Activation::Disabled);
        Ok(())
    }

    #[test]
    fn startup_activates_defaults_and_restores_only_unexpired_sessions() -> Result<()> {
        let mut app = App::new(Some(Settings::default()), Language::Japanese, STARTUP_OFF)?;
        app.restore()?;
        assert!(app.settings.options.sleep && app.settings.options.display);
        assert!(app.session.as_ref().unwrap().deadline.is_none());

        app.settings.period = Period::HalfHour;
        let expires_at = SystemTime::now() + Duration::from_secs(30);
        app.settings.activation = Activation::Enabled {
            expires_at: Some(expires_at),
        };
        app.restore()?;
        let remaining = app.session.as_ref().unwrap().deadline.unwrap() - Instant::now();
        assert!(remaining <= Duration::from_secs(30));
        assert!(
            app.settings.activation
                == Activation::Enabled {
                    expires_at: Some(expires_at)
                }
        );

        app.settings.activation = Activation::Enabled {
            expires_at: Some(UNIX_EPOCH),
        };
        app.restore()?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Disabled);
        Ok(())
    }

    #[test]
    fn unreadable_settings_start_inactive_and_require_explicit_replacement() -> Result<()> {
        let mut app = App::new(None, Language::English, STARTUP_OFF)?;
        app.restore()?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Disabled);

        app.handle_menu(SetPeriod(Period::OneHour))?;
        app.persist_settings(false, |_| panic!("unreadable settings must be preserved"))?;
        app.refresh_menu()?;
        assert_eq!(app.settings_menu.text(), "Settings (not saved)");
        assert_eq!(app.save_settings_item.text(), "Replace saved settings");
        let write_error =
            app.persist_settings(true, |_| Err(io::ErrorKind::PermissionDenied.into()));
        assert!(write_error.is_err());
        assert!(app.saved_settings.is_none());
        assert!(app.save_settings_item.is_enabled());

        let mut written = None;
        app.persist_settings(true, |settings| {
            written = Some(settings);
            Ok(())
        })?;
        assert!(written == Some(app.settings));
        assert!(app.saved_settings == written);
        app.refresh_menu()?;
        assert_eq!(app.settings_menu.text(), "Settings");
        assert!(!app.save_settings_item.is_enabled());
        Ok(())
    }

    #[test]
    fn failed_setting_save_is_visible_and_retries_only_on_request() -> Result<()> {
        let settings = Settings {
            activation: Activation::Disabled,
            ..Settings::default()
        };
        let mut app = App::new(Some(settings), Language::English, STARTUP_OFF)?;
        app.handle_menu(SetPeriod(Period::OneHour))?;

        let write_error =
            app.persist_settings(false, |_| Err(io::ErrorKind::PermissionDenied.into()));
        assert!(write_error.is_err());
        assert!(app.saved_settings == Some(settings));
        app.refresh_menu()?;
        assert_eq!(app.settings_menu.text(), "Settings (not saved)");
        assert_eq!(app.save_settings_item.text(), "Retry saving settings");
        assert!(app.save_settings_item.is_enabled());

        app.persist_settings(false, |_| {
            panic!("automatic events must not repeat the failed write")
        })?;
        app.persist_settings(true, |settings| {
            assert!(settings.period == Period::OneHour);
            Ok(())
        })?;
        app.refresh_menu()?;
        assert_eq!(app.settings_menu.text(), "Settings");
        assert!(!app.save_settings_item.is_enabled());
        Ok(())
    }

    #[test]
    fn unavailable_login_registration_only_disables_the_startup_item() -> Result<()> {
        let mut app = App::new(Some(Settings::default()), Language::English, None)?;
        app.restore()?;
        assert!(app.session.is_some());
        assert!(!app.startup.is_enabled());
        app.refresh_menu()?;
        assert!(!app.save_settings_item.is_enabled());
        Ok(())
    }

    #[test]
    fn offers_to_update_startup_when_the_executable_has_moved() -> Result<()> {
        let mut app = App::new(
            Some(Settings::default()),
            Language::English,
            Some(Registration::Elsewhere),
        )?;
        app.refresh_menu_labels();
        assert!(app.startup.is_checked());
        assert_eq!(
            app.startup.text(),
            Language::English.text().startup_elsewhere
        );
        assert!(app.update_startup.as_ref().unwrap().is_enabled());

        assert!(
            app.set_startup(true, |_| Err(io::ErrorKind::PermissionDenied.into()))
                .is_err()
        );
        app.refresh_menu_labels();
        assert!(app.update_startup.as_ref().unwrap().is_enabled());

        app.set_startup(true, |enabled| {
            assert!(enabled);
            Ok(())
        })?;
        app.refresh_menu_labels();
        assert_eq!(app.startup.text(), "Start at login");
        assert!(!app.update_startup.as_ref().unwrap().is_enabled());
        Ok(())
    }

    #[test]
    fn changing_period_preserves_valid_activation_when_the_session_is_unavailable() -> Result<()> {
        let mut app = App::new(Some(Settings::default()), Language::Japanese, STARTUP_OFF)?;
        // A failed restoration can leave the saved activation enabled without a session.
        assert!(app.session.is_none());

        let before = SystemTime::now();
        app.handle_menu(SetPeriod(Period::HalfHour))?;
        assert!(app.settings.period == Period::HalfHour);
        let Activation::Enabled {
            expires_at: Some(expires_at),
        } = app.settings.activation
        else {
            panic!("a pending timed activation must have an expiration");
        };
        assert!(expires_at >= before + Duration::from_secs(30 * 60));
        assert!(expires_at <= SystemTime::now() + Duration::from_secs(30 * 60));

        app.handle_menu(SetPeriod(Period::Unlimited))?;
        assert!(app.settings.period == Period::Unlimited);
        assert!(app.settings.activation == Activation::Enabled { expires_at: None });
        assert!(app.session.is_none());
        Ok(())
    }

    #[test]
    fn failed_power_restore_can_be_retried_or_explicitly_disabled() -> Result<()> {
        let mut app = App::new(Some(Settings::default()), Language::English, STARTUP_OFF)?;
        let failed_restore = |_: &mut App, _| Err(io::ErrorKind::PermissionDenied.into());
        assert!(app.restore_with(failed_restore).is_err());
        app.refresh_menu()?;
        assert!(app.restore_failed);
        assert!(app.session.is_none());
        assert_eq!(app.toggle.text(), "Disable");
        assert!(
            app.menu
                .items()
                .iter()
                .any(|item| item.id() == app.retry_restore.id())
        );

        app.handle_menu(RetryRestore)?;
        app.refresh_menu()?;
        assert!(app.session.is_some());
        assert!(!app.restore_failed);
        assert!(
            !app.menu
                .items()
                .iter()
                .any(|item| item.id() == app.retry_restore.id())
        );

        app.release_session();
        assert!(app.restore_with(failed_restore).is_err());
        app.handle_menu(Toggle)?;
        app.restore()?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Disabled);
        assert!(!app.restore_failed);
        Ok(())
    }

    #[test]
    fn power_events_restore_only_active_unexpired_sessions() -> Result<()> {
        let mut app = App::new(Some(Settings::default()), Language::Japanese, STARTUP_OFF)?;
        app.restore()?;

        let hwnd = app.tray.window_handle();
        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        assert_ne!(taskbar_created, 0);
        assert_ne!(
            unsafe {
                SetWindowSubclass(
                    hwnd,
                    Some(tray_window),
                    SUBCLASS_ID,
                    taskbar_created as usize,
                )
            },
            0
        );
        let send_power_event = |app: &mut App, event: u32| -> io::Result<()> {
            unsafe { SendMessageW(hwnd, WM_POWERBROADCAST, event as usize, 0) };
            let mut message = MSG::default();
            assert_ne!(
                unsafe {
                    PeekMessageW(
                        &mut message,
                        null_mut(),
                        POWER_EVENT,
                        POWER_EVENT,
                        PM_REMOVE,
                    )
                },
                0
            );
            assert!(message.hwnd.is_null());
            assert_eq!(message.wParam, event as usize);
            app.on_power_event(message.wParam as u32)
        };

        send_power_event(&mut app, PBT_APMSUSPEND)?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Enabled { expires_at: None });
        send_power_event(&mut app, PBT_APMRESUMEAUTOMATIC)?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Enabled { expires_at: None });
        send_power_event(&mut app, PBT_APMRESUMESUSPEND)?;
        assert!(app.session.as_ref().unwrap().deadline.is_none());

        app.handle_menu(SetPeriod(Period::HalfHour))?;
        let expires_at = SystemTime::now() + Duration::from_secs(30);
        app.start(Some(expires_at))?;
        send_power_event(&mut app, PBT_APMSUSPEND)?;
        send_power_event(&mut app, PBT_APMRESUMEAUTOMATIC)?;
        send_power_event(&mut app, PBT_APMRESUMESUSPEND)?;
        let deadline = app.session.as_ref().unwrap().deadline.unwrap();
        assert!(deadline.saturating_duration_since(Instant::now()) <= Duration::from_secs(30));
        assert!(
            app.settings.activation
                == Activation::Enabled {
                    expires_at: Some(expires_at)
                }
        );

        send_power_event(&mut app, PBT_APMSUSPEND)?;
        app.settings.activation = Activation::Enabled {
            expires_at: Some(UNIX_EPOCH),
        };
        send_power_event(&mut app, PBT_APMRESUMEAUTOMATIC)?;
        send_power_event(&mut app, PBT_APMRESUMESUSPEND)?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Disabled);

        send_power_event(&mut app, PBT_APMSUSPEND)?;
        send_power_event(&mut app, PBT_APMRESUMEAUTOMATIC)?;
        send_power_event(&mut app, PBT_APMRESUMESUSPEND)?;
        assert!(app.session.is_none());
        assert!(app.settings.activation == Activation::Disabled);
        Ok(())
    }
}
