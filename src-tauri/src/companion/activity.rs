//! What kind of work the app in front is (code, a call, a game…), so the
//! island can match its mood to it. Only the program's name is classified;
//! the window title is never looked at here.

use std::sync::{LazyLock, Mutex};

use serde::Serialize;

pub const ACTIVITY_EVENT: &str = "companion://activity";

/// Mirrors `ActivityCategory` in `src/ipc/tools.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Code,
    Ai,
    Video,
    Design,
    Browser,
    Chat,
    Meeting,
    Game,
    Other,
}

/// The app in front. Mirrors `Activity` in `src/ipc/tools.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Activity {
    /// A friendly name ("VS Code"), else the program's own.
    pub app: String,
    pub category: Category,
}

/// Program names (lowercase, without `.exe`), their friendly name and kind.
const APPS: &[(&str, &str, Category)] = &[
    ("code", "VS Code", Category::Code),
    ("cursor", "Cursor", Category::Code),
    ("zed", "Zed", Category::Code),
    ("devenv", "Visual Studio", Category::Code),
    ("idea64", "IntelliJ IDEA", Category::Code),
    ("pycharm64", "PyCharm", Category::Code),
    ("windowsterminal", "Terminal", Category::Code),
    ("wt", "Terminal", Category::Code),
    ("powershell", "PowerShell", Category::Code),
    ("pwsh", "PowerShell", Category::Code),
    ("cmd", "Command Prompt", Category::Code),
    ("claude", "Claude", Category::Ai),
    ("codex", "Codex", Category::Ai),
    ("antigravity", "Antigravity", Category::Ai),
    ("adobe premiere pro", "Premiere Pro", Category::Video),
    ("afterfx", "After Effects", Category::Video),
    ("resolve", "DaVinci Resolve", Category::Video),
    ("adobe media encoder", "Media Encoder", Category::Video),
    ("photoshop", "Photoshop", Category::Design),
    ("illustrator", "Illustrator", Category::Design),
    ("figma", "Figma", Category::Design),
    ("blender", "Blender", Category::Design),
    ("chrome", "Chrome", Category::Browser),
    ("msedge", "Edge", Category::Browser),
    ("firefox", "Firefox", Category::Browser),
    ("brave", "Brave", Category::Browser),
    ("opera", "Opera", Category::Browser),
    ("vivaldi", "Vivaldi", Category::Browser),
    ("arc", "Arc", Category::Browser),
    ("discord", "Discord", Category::Chat),
    ("slack", "Slack", Category::Chat),
    ("telegram", "Telegram", Category::Chat),
    ("whatsapp", "WhatsApp", Category::Chat),
    ("teams", "Teams", Category::Meeting),
    ("ms-teams", "Teams", Category::Meeting),
    ("zoom", "Zoom", Category::Meeting),
    ("steam", "Steam", Category::Game),
    ("epicgameslauncher", "Epic Games", Category::Game),
];

/// The friendly name and kind of a program (its name without `.exe`, any case).
pub fn classify(exe: &str) -> (String, Category) {
    let stem = exe.trim();
    let stem = stem
        .strip_suffix(".exe")
        .or_else(|| stem.strip_suffix(".EXE"))
        .unwrap_or(stem);
    let lower = stem.to_lowercase();
    APPS.iter().find(|(name, _, _)| *name == lower).map_or_else(
        || (stem.to_owned(), Category::Other),
        |&(_, friendly, category)| (friendly.to_owned(), category),
    )
}

/// The last activity announced, for the command.
static LAST: LazyLock<Mutex<Option<Activity>>> = LazyLock::new(Mutex::default);

/// Remembers the app in front; the activity to announce when it changed.
pub fn update(exe: &str) -> Option<Activity> {
    let (app, category) = classify(exe);
    let activity = Activity { app, category };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() == Some(&activity) {
        return None;
    }
    *last = Some(activity.clone());
    Some(activity)
}

/// Forgets it (the companion turned off): turned on again, it is announced afresh.
pub fn clear() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The app in front as last announced; None before the first look, or with
/// the companion off.
#[tauri::command]
pub fn companion_activity() -> Option<Activity> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_known_apps_whatever_their_case() {
        assert_eq!(classify("Code"), ("VS Code".into(), Category::Code));
        assert_eq!(
            classify("WINDOWSTERMINAL"),
            ("Terminal".into(), Category::Code)
        );
        assert_eq!(classify("pwsh.exe"), ("PowerShell".into(), Category::Code));
        assert_eq!(classify("claude"), ("Claude".into(), Category::Ai));
        assert_eq!(
            classify("Adobe Premiere Pro"),
            ("Premiere Pro".into(), Category::Video)
        );
        assert_eq!(
            classify("AfterFX"),
            ("After Effects".into(), Category::Video)
        );
        assert_eq!(
            classify("Resolve"),
            ("DaVinci Resolve".into(), Category::Video)
        );
        assert_eq!(classify("blender"), ("Blender".into(), Category::Design));
        assert_eq!(classify("msedge"), ("Edge".into(), Category::Browser));
        assert_eq!(classify("WhatsApp"), ("WhatsApp".into(), Category::Chat));
        assert_eq!(classify("ms-teams"), ("Teams".into(), Category::Meeting));
        assert_eq!(classify("Zoom"), ("Zoom".into(), Category::Meeting));
        assert_eq!(
            classify("EpicGamesLauncher"),
            ("Epic Games".into(), Category::Game)
        );
    }

    #[test]
    fn unknown_apps_keep_their_own_name() {
        assert_eq!(classify("notepad"), ("notepad".into(), Category::Other));
        assert_eq!(classify("Spotify.exe"), ("Spotify".into(), Category::Other));
        // Only whole names: "codes" is not VS Code.
        assert_eq!(classify("codes"), ("codes".into(), Category::Other));
    }

    #[test]
    fn serializes_as_the_frontend_expects() {
        let json = serde_json::to_value(Activity {
            app: "Zoom".into(),
            category: Category::Meeting,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "app": "Zoom", "category": "meeting" })
        );
    }
}
