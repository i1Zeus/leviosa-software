//! English and Arabic for the parts Windows draws. The page translates itself.
use windows::Win32::Globalization::GetUserDefaultUILanguage;

pub fn arabic(setting: &str) -> bool {
    // The low ten bits are the language; 1 is Arabic.
    setting == "ar" || (setting == "system" && unsafe { GetUserDefaultUILanguage() } & 0x3FF == 1)
}

pub fn tr(arabic: bool, english: &'static str) -> &'static str {
    if !arabic {
        return english;
    }
    match english {
        "Open Leviosa Software" => "فتح Leviosa Software",
        "Mute / unmute" => "كتم / إلغاء الكتم",
        "Badge while muted" => "شارة عند الكتم",
        "Popup on shortcut" => "تنبيه عند الاختصار",
        "Compact window" => "نافذة مصغرة",
        "Quit" => "إنهاء",
        "Update available" => "يتوفر تحديث",
        "Update to" => "التحديث إلى",
        "MIC MUTED" => "الميكروفون مكتوم",
        "Microphone muted" => "تم كتم الميكروفون",
        "Microphone live" => "الميكروفون يعمل",
        "muted" => "مكتوم",
        "live" => "يعمل",
        "volume" => "مستوى الصوت",
        "no microphone" => "لا يوجد ميكروفون",
        _ => english,
    }
}
