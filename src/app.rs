use crate::language::Language;
use crate::power::{Options, Request};
use std::error::Error;
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EndMenu, GetMessageW, KillTimer, MB_ICONERROR, MB_OK, MSG, MessageBoxW,
    PBT_APMRESUMEAUTOMATIC, PBT_APMSUSPEND, PostThreadMessageW, SetTimer, TranslateMessage, WM_APP,
    WM_ENDSESSION, WM_NCDESTROY, WM_POWERBROADCAST,
};
use windows_sys::w;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MENU_EVENT: u32 = WM_APP;
const SESSION_TIMER: u32 = WM_APP + 1;
const STOP_SESSION: u32 = WM_APP + 2;
const TIMER_ID: usize = 0x4B49;
const SUBCLASS_ID: usize = 1;

struct Period {
    id: &'static str,
    duration: Option<Duration>,
}

const PERIODS: [Period; 4] = [
    Period {
        id: "30m",
        duration: Some(Duration::from_secs(30 * 60)),
    },
    Period {
        id: "1h",
        duration: Some(Duration::from_secs(60 * 60)),
    },
    Period {
        id: "2h",
        duration: Some(Duration::from_secs(2 * 60 * 60)),
    },
    Period {
        id: "unlimited",
        duration: None,
    },
];

struct Session {
    request: Request,
    deadline: Option<Instant>,
}

struct App {
    session: Option<Session>,
    tray: TrayIcon,
    toggle: MenuItem,
    sleep: CheckMenuItem,
    display: CheckMenuItem,
    periods: [CheckMenuItem; PERIODS.len()],
    period_menu: Submenu,
    settings: Submenu,
    japanese: CheckMenuItem,
    english: CheckMenuItem,
    exit: MenuItem,
    options: Options,
    period: usize,
    language: Language,
}

impl App {
    fn new(language: Language) -> Result<Self> {
        let text = language.text();
        let options = Options {
            sleep: true,
            display: false,
        };
        let toggle = MenuItem::with_id("toggle", text.enable, true, None);
        let sleep = CheckMenuItem::with_id("sleep", text.prevent_sleep, true, options.sleep, None);
        let display =
            CheckMenuItem::with_id("display", text.keep_display_on, true, options.display, None);
        let periods = std::array::from_fn(|index| {
            CheckMenuItem::with_id(
                PERIODS[index].id,
                text.periods[index],
                true,
                index == 0,
                None,
            )
        });
        let period_menu = Submenu::new(text.duration, true);
        for period in &periods {
            period_menu.append(period)?;
        }
        let settings = Submenu::with_items(text.settings, true, &[&sleep, &display])?;
        let japanese =
            CheckMenuItem::with_id("ja", "日本語", true, language == Language::Japanese, None);
        let english =
            CheckMenuItem::with_id("en", "English", true, language == Language::English, None);
        let languages = Submenu::with_items("言語 / Language", true, &[&japanese, &english])?;
        let exit = MenuItem::with_id("exit", text.exit, true, None);
        let menu = Menu::with_items(&[
            &toggle,
            &PredefinedMenuItem::separator(),
            &period_menu,
            &settings,
            &languages,
            &PredefinedMenuItem::separator(),
            &exit,
        ])?;
        let tray = TrayIconBuilder::new()
            .with_icon(tray_icon(false)?)
            .with_tooltip(language.tooltip(false, 0))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .build()?;
        Ok(Self {
            session: None,
            tray,
            toggle,
            sleep,
            display,
            periods,
            period_menu,
            settings,
            japanese,
            english,
            exit,
            options,
            period: 0,
            language,
        })
    }

    fn handle_menu(&mut self, command: &str) -> Result<()> {
        match command {
            "toggle" if self.session.is_some() => self.stop(),
            "toggle" if self.options.any() => self.start()?,
            "sleep" => self.set_options(Options {
                sleep: self.sleep.is_checked(),
                ..self.options
            })?,
            "display" => self.set_options(Options {
                display: self.display.is_checked(),
                ..self.options
            })?,
            "ja" => self.set_language(Language::Japanese)?,
            "en" => self.set_language(Language::English)?,
            period => {
                if let Some(index) = PERIODS.iter().position(|choice| choice.id == period) {
                    if let Some(session) = &mut self.session {
                        let deadline = new_deadline(index);
                        arm_timer(self.tray.window_handle(), deadline)?;
                        session.deadline = deadline;
                    }
                    self.period = index;
                }
            }
        }
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        let request = Request::new(self.options, self.language.text().power_reason)?;
        let deadline = new_deadline(self.period);
        arm_timer(self.tray.window_handle(), deadline)?;
        self.session = Some(Session { request, deadline });
        Ok(())
    }

    fn stop(&mut self) {
        self.session = None;
        unsafe { KillTimer(self.tray.window_handle(), TIMER_ID) };
    }

    fn set_options(&mut self, options: Options) -> Result<()> {
        if !options.any() {
            self.stop();
        } else if let Some(session) = &mut self.session {
            // Acquire the new requests before releasing the previous ones.
            session.request = Request::new(options, self.language.text().power_reason)?;
        }
        self.options = options;
        Ok(())
    }

    fn set_language(&mut self, language: Language) -> io::Result<()> {
        if language != self.language {
            if let Some(session) = &mut self.session {
                session.request = Request::new(self.options, language.text().power_reason)?;
            }
            self.language = language;
        }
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
        self.toggle.set_text(if self.session.is_some() {
            text.disable
        } else {
            text.enable
        });
        self.sleep.set_text(text.prevent_sleep);
        self.display.set_text(text.keep_display_on);
        self.period_menu.set_text(text.duration);
        self.settings.set_text(text.settings);
        self.exit.set_text(text.exit);
        self.toggle.set_enabled(self.options.any());
        self.sleep.set_checked(self.options.sleep);
        self.display.set_checked(self.options.display);
        for (index, item) in self.periods.iter().enumerate() {
            item.set_text(text.periods[index]);
            item.set_checked(index == self.period);
        }
        self.japanese
            .set_checked(self.language == Language::Japanese);
        self.english.set_checked(self.language == Language::English);
    }

    fn refresh_menu(&self) -> Result<()> {
        self.refresh_menu_labels();
        let active = self.session.is_some();
        let tooltip = self.language.tooltip(active, self.period);
        self.tray.set_tooltip(Some(tooltip))?;
        self.tray.set_icon(Some(tray_icon(active)?))?;
        Ok(())
    }
}

pub fn run(language: &mut Language) -> Result<()> {
    let Some(_instance) = single_instance()? else {
        return Ok(());
    };
    // The native menu handles clicks. Discard the unused pointer events.
    TrayIconEvent::set_event_handler(Some(|_| {}));
    let mut app = App::new(*language)?;
    if unsafe { SetWindowSubclass(app.tray.window_handle(), Some(tray_window), SUBCLASS_ID, 0) }
        == 0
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

    loop {
        let mut msg = MSG::default();
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            -1 => return Err(io::Error::last_os_error().into()),
            0 => break,
            _ => {}
        }
        let result = match msg.message {
            MENU_EVENT if msg.hwnd.is_null() => {
                let Ok(event) = receive.try_recv() else {
                    continue;
                };
                let command = event.id().as_ref();
                if command == "exit" {
                    break;
                }
                // A queued "disable" can arrive just after expiry.
                if app.expire_if_due() && command == "toggle" {
                    Ok(())
                } else {
                    app.handle_menu(command)
                }
            }
            SESSION_TIMER if msg.hwnd.is_null() => app.on_timer().map_err(Into::into),
            STOP_SESSION if msg.hwnd.is_null() => {
                app.stop();
                Ok(())
            }
            _ => {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                continue;
            }
        };
        if result.is_err() {
            app.stop();
        }
        *language = app.language;
        app.refresh_menu()?;
        if let Err(error) = result {
            show_error(&format!(
                "{}\n{error}",
                app.language.text().power_update_error
            ));
        }
    }
    app.stop();
    Ok(())
}

fn new_deadline(period: usize) -> Option<Instant> {
    PERIODS[period]
        .duration
        .map(|duration| Instant::now() + duration)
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
    _: usize,
) -> LRESULT {
    match message {
        WM_POWERBROADCAST if matches!(wparam as u32, PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC) => unsafe {
            PostThreadMessageW(GetCurrentThreadId(), STOP_SESSION, 0, 0);
            EndMenu();
        },
        WM_ENDSESSION if wparam != 0 => unsafe {
            PostThreadMessageW(GetCurrentThreadId(), STOP_SESSION, 0, 0);
            EndMenu();
        },
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(hwnd, Some(tray_window), SUBCLASS_ID);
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PM_REMOVE, PeekMessageW};

    #[test]
    fn changing_language_translates_the_menu_and_preserves_the_active_period() -> Result<()> {
        let mut app = App::new(Language::Japanese)?;
        assert_eq!(app.toggle.text(), "有効にする");
        app.handle_menu("2h")?;
        app.handle_menu("toggle")?;
        let deadline = app.session.as_ref().unwrap().deadline;

        app.handle_menu("en")?;
        app.refresh_menu_labels();
        assert_eq!(app.toggle.text(), "Disable");
        assert_eq!(app.period_menu.text(), "Duration");
        assert_eq!(app.periods[2].text(), "2 hours");
        assert!(app.periods[2].is_checked());
        assert!(app.english.is_checked());
        assert!(!app.japanese.is_checked());
        assert_eq!(
            app.language.tooltip(true, app.period),
            "kippa — Active (2 hours)"
        );
        assert_eq!(app.session.as_ref().unwrap().deadline, deadline);

        app.handle_menu("ja")?;
        app.refresh_menu_labels();
        assert_eq!(app.toggle.text(), "無効にする");
        assert_eq!(
            app.language.tooltip(true, app.period),
            "kippa — 有効（2時間）"
        );
        assert!(app.japanese.is_checked());
        assert_eq!(app.session.as_ref().unwrap().deadline, deadline);
        Ok(())
    }

    #[test]
    fn native_timer_ends_the_session_after_changing_its_period() -> Result<()> {
        let mut app = App::new(Language::Japanese)?;
        assert!(app.session.is_none());
        app.handle_menu("toggle")?;
        assert!(app.session.as_ref().unwrap().deadline.is_some());

        app.handle_menu("unlimited")?;
        app.on_timer()?;
        assert!(app.session.as_ref().unwrap().deadline.is_none());

        app.display.set_checked(true);
        app.handle_menu("display")?;
        app.sleep.set_checked(false);
        app.handle_menu("sleep")?;
        assert!(app.session.is_some());

        app.handle_menu("1h")?;
        let deadline = Instant::now() + Duration::from_millis(30);
        app.session.as_mut().unwrap().deadline = Some(deadline);
        arm_timer(app.tray.window_handle(), Some(deadline))?;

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
        Ok(())
    }
}
