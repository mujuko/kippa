use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::System::SystemServices::LANG_JAPANESE;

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

    pub fn tooltip(self, active: bool, period: usize) -> String {
        let text = self.text();
        if !active {
            return format!("kippa — {}", text.inactive);
        }
        let period = text.periods[period];
        match self {
            Self::Japanese => format!("kippa — {}（{period}）", text.active),
            Self::English => format!("kippa — {} ({period})", text.active),
        }
    }
}

pub struct Text {
    pub enable: &'static str,
    pub disable: &'static str,
    pub prevent_sleep: &'static str,
    pub keep_display_on: &'static str,
    pub duration: &'static str,
    pub periods: [&'static str; 4],
    pub settings: &'static str,
    pub exit: &'static str,
    pub active: &'static str,
    pub inactive: &'static str,
    pub startup_error: &'static str,
    pub event_registration_error: &'static str,
    pub power_update_error: &'static str,
    pub power_reason: &'static str,
}

const JAPANESE: Text = Text {
    enable: "有効にする",
    disable: "無効にする",
    prevent_sleep: "自動スリープを防止",
    keep_display_on: "ディスプレイの自動消灯を防止",
    duration: "有効期間",
    periods: ["30分間", "1時間", "2時間", "無期限"],
    settings: "設定",
    exit: "終了",
    active: "有効",
    inactive: "無効",
    startup_error: "kippa を起動または継続できませんでした。",
    event_registration_error: "電源イベントを登録できませんでした。",
    power_update_error: "電源要求を更新できませんでした。",
    power_reason: "kippa でユーザーが電源要求を有効にしました。",
};

const ENGLISH: Text = Text {
    enable: "Enable",
    disable: "Disable",
    prevent_sleep: "Prevent automatic sleep",
    keep_display_on: "Keep the display on",
    duration: "Duration",
    periods: ["30 minutes", "1 hour", "2 hours", "Indefinitely"],
    settings: "Settings",
    exit: "Exit",
    active: "Active",
    inactive: "Inactive",
    startup_error: "kippa could not start or continue running.",
    event_registration_error: "Could not register for power events.",
    power_update_error: "Could not update the power request.",
    power_reason: "The user enabled a power request in kippa.",
};
