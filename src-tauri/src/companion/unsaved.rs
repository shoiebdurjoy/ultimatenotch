//! Unsaved work: editors mark a window's title when a file has changes not
//! yet saved ("● main.rs - Visual Studio Code", "*notes.txt - Notepad").
//! The companion reads the titles of open windows when it says good night,
//! and only names the apps; nothing is kept.

/// The app a window's title says has unsaved changes, if it says so.
pub fn unsaved_app(title: &str) -> Option<String> {
    let title = title.trim();
    let app = || {
        title
            .rsplit_once(" - ")
            .map(|(_, app)| app.trim().to_owned())
            .filter(|a| !a.is_empty())
    };
    // VS Code, Cursor, Antigravity and other Code-based editors: a dot.
    let dot = title.starts_with("● ") || title.contains(" ● ");
    // Notepad, Notepad++, many others: a star before the file's name.
    let star = title.starts_with('*') && title.len() > 1;
    if dot || star {
        app().or_else(|| Some("Editor".into()))
    } else {
        None
    }
}

/// The apps with unsaved changes right now, one entry per window.
#[tauri::command]
pub async fn companion_unsaved() -> Vec<String> {
    crate::platform::window_titles()
        .iter()
        .filter_map(|t| unsaved_app(t))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_marks_editors_put_in_titles() {
        assert_eq!(
            unsaved_app("● main.rs - quiera - Visual Studio Code").as_deref(),
            Some("Visual Studio Code")
        );
        assert_eq!(
            unsaved_app("*notes.txt - Notepad").as_deref(),
            Some("Notepad")
        );
        assert_eq!(
            unsaved_app("*new 1 - Notepad++").as_deref(),
            Some("Notepad++")
        );
        assert_eq!(unsaved_app("*").as_deref(), None);
        assert_eq!(unsaved_app("main.rs - quiera - Visual Studio Code"), None);
        assert_eq!(unsaved_app("YouTube - Google Chrome"), None);
    }
}
