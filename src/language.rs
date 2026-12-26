use crate::settings::Period;
use std::ptr::null;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::SystemServices::LANG_JAPANESE;
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Japanese,
    English,
}

impl Language {
    pub fn system() -> Self {
        let language_id = unsafe { GetUserDefaultUILanguage() };
        // The low ten bits of a Windows LANGID identify the primary language.
        if u32::from(language_id & 0x03ff) == LANG_JAPANESE {
            Self::Japanese
        } else {
            Self::English
        }
    }

    pub fn text(self) -> &'static Text {
        match self {
            Self::Japanese => &JAPANESE,
            Self::English => &ENGLISH,
        }
    }

    pub fn tooltip(self, active: bool, expires_at: Option<SystemTime>) -> String {
        let text = self.text();
        if !active {
            return format!("kippa — {}", text.inactive);
        }
        if let Some(expires_at) = expires_at {
            return match (self, local_end_time(expires_at)) {
                (Self::Japanese, Some(end)) => format!("kippa — {}（{end}まで）", text.active),
                (Self::English, Some(end)) => format!("kippa — {} (until {end})", text.active),
                (_, None) => format!("kippa — {}", text.active),
            };
        }
        match self {
            Self::Japanese => format!("kippa — {}（{}）", text.active, text.unlimited),
            Self::English => format!("kippa — {} ({})", text.active, text.unlimited),
        }
    }
}

fn local_end_time(expires_at: SystemTime) -> Option<String> {
    // FILETIME counts 100 ns intervals from 1601-01-01 UTC.
    const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;
    let since_epoch = expires_at.duration_since(UNIX_EPOCH).ok()?;
    let ticks = u64::try_from(since_epoch.as_nanos() / 100).ok()?;
    let ticks = UNIX_EPOCH_FILETIME.checked_add(ticks)?;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    if unsafe { FileTimeToSystemTime(&file_time, &mut utc) } == 0
        || unsafe { SystemTimeToTzSpecificLocalTimeEx(null(), &utc, &mut local) } == 0
    {
        return None;
    }
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute, local.wSecond
    ))
}

pub struct Text {
    pub enable: &'static str,
    pub disable: &'static str,
    pub prevent_sleep: &'static str,
    pub keep_display_on: &'static str,
    pub start_at_login: &'static str,
    pub startup_elsewhere: &'static str,
    pub update_startup: &'static str,
    pub replace_saved_settings: &'static str,
    pub retry_save_settings: &'static str,
    pub duration: &'static str,
    half_hour: &'static str,
    one_hour: &'static str,
    two_hours: &'static str,
    unlimited: &'static str,
    pub settings: &'static str,
    pub settings_unsaved: &'static str,
    pub exit: &'static str,
    pub active: &'static str,
    pub inactive: &'static str,
    pub restore_failed: &'static str,
    pub retry_restore: &'static str,
    pub startup_error: &'static str,
    pub event_registration_error: &'static str,
    pub power_update_error: &'static str,
    pub startup_query_error: &'static str,
    pub startup_update_error: &'static str,
    pub settings_load_error: &'static str,
    pub settings_save_error: &'static str,
    pub power_reason: &'static str,
}

impl Text {
    pub fn period_label(&self, period: Period) -> &'static str {
        match period {
            Period::HalfHour => self.half_hour,
            Period::OneHour => self.one_hour,
            Period::TwoHours => self.two_hours,
            Period::Unlimited => self.unlimited,
        }
    }
}

const JAPANESE: Text = Text {
    enable: "有効にする",
    disable: "無効にする",
    prevent_sleep: "自動スリープを防止",
    keep_display_on: "ディスプレイの自動消灯を防止",
    start_at_login: "ログイン時に自動起動",
    startup_elsewhere: "ログイン時に自動起動（別の場所に登録済み）",
    update_startup: "自動起動の登録先を更新",
    replace_saved_settings: "保存済みの設定を上書き",
    retry_save_settings: "設定の保存を再試行",
    duration: "有効期間",
    half_hour: "30分間",
    one_hour: "1時間",
    two_hours: "2時間",
    unlimited: "無期限",
    settings: "設定",
    settings_unsaved: "設定（未保存）",
    exit: "終了",
    active: "有効",
    inactive: "無効",
    restore_failed: "抑制の復元に失敗しました",
    retry_restore: "抑制の復元を再試行",
    startup_error: "kippaを起動または継続できませんでした。",
    event_registration_error: "電源イベントを登録できませんでした。",
    power_update_error: "電源要求を更新できませんでした。",
    startup_query_error: "ログイン時の自動起動設定を読み込めませんでした。",
    startup_update_error: "ログイン時の自動起動設定を変更できませんでした。",
    settings_load_error: "保存済みの設定を読み込めなかったため、抑制を無効にして起動しました。現在の設定を保存するには「設定 → 保存済みの設定を上書き」を選んでください。",
    settings_save_error: "設定を保存できませんでした。",
    power_reason: "kippaでユーザーが電源要求を有効にしました。",
};

const ENGLISH: Text = Text {
    enable: "Enable",
    disable: "Disable",
    prevent_sleep: "Prevent automatic sleep",
    keep_display_on: "Keep the display on",
    start_at_login: "Start at login",
    startup_elsewhere: "Start at login (registered elsewhere)",
    update_startup: "Update start-at-login path",
    replace_saved_settings: "Replace saved settings",
    retry_save_settings: "Retry saving settings",
    duration: "Duration",
    half_hour: "30 minutes",
    one_hour: "1 hour",
    two_hours: "2 hours",
    unlimited: "Indefinitely",
    settings: "Settings",
    settings_unsaved: "Settings (not saved)",
    exit: "Exit",
    active: "Active",
    inactive: "Inactive",
    restore_failed: "Could not restore power requests",
    retry_restore: "Retry restoring power requests",
    startup_error: "kippa could not start or continue running.",
    event_registration_error: "Could not register for power events.",
    power_update_error: "Could not update the power request.",
    startup_query_error: "Could not read the start-at-login setting.",
    startup_update_error: "Could not change the start-at-login setting.",
    settings_load_error: "kippa started inactive because its saved settings could not be read. To save your current preferences, select Settings → Replace saved settings.",
    settings_save_error: "Could not save settings.",
    power_reason: "The user enabled a power request in kippa.",
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn timed_tooltips_display_the_local_expiration_in_both_languages() {
        let expires_at = UNIX_EPOCH + Duration::from_secs(1_800_000_001);
        let end = local_end_time(expires_at).expect("Windows should convert the expiration");
        assert_eq!(end.len(), 19);
        assert!(end.ends_with(":01"));
        assert_eq!(
            Language::English.tooltip(true, Some(expires_at)),
            format!("kippa — Active (until {end})")
        );
        assert_eq!(
            Language::Japanese.tooltip(true, Some(expires_at)),
            format!("kippa — 有効（{end}まで）")
        );
        assert_eq!(
            Language::English.tooltip(true, None),
            "kippa — Active (Indefinitely)"
        );
    }
}
