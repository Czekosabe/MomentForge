//! "Pokaż w Eksploratorze": opens Windows Explorer with a file selected. Nothing is moved, renamed or deleted; the file is only revealed.

#[cfg(not(test))]
use std::os::windows::process::CommandExt;
use std::path::Path;
#[cfg(not(test))]
use std::process::Command;

/// Builds the exact argument Explorer expects: `/select,"<path>"` (the quotes belong to the path, not to the whole argument).
#[must_use]
pub fn select_argument(path: &str) -> String {
    format!("/select,\"{path}\"")
}

/// A path that is safe to hand to Explorer: it must not contain a quote or a control character (those could end the quoted argument).
#[must_use]
pub fn is_revealable(path: &str) -> bool {
    !path.is_empty() && !path.chars().any(|c| c == '"' || c.is_control())
}

/// Reveals `path` in Explorer.
///
/// # Errors
/// The path is unsuitable, the file does not exist, or Explorer could not be started.
pub fn reveal(path: &Path) -> Result<(), String> {
    let s = path.to_string_lossy();
    if !is_revealable(&s) {
        return Err("ścieżka zawiera niedozwolone znaki".into());
    }
    if !path.exists() {
        return Err("plik nie istnieje (dysk odłączony lub plik przeniesiony)".into());
    }
    // Task 056: the tests and the evidence build only record the request (Explorer is a window of the user's desktop)
    #[cfg(test)]
    {
        crate::fictional::record_reveal(path);
        Ok(())
    }
    #[cfg(not(test))]
    Command::new("explorer.exe")
        .raw_arg(select_argument(&s))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("nie uruchomiono Eksploratora: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{is_revealable, select_argument};

    #[test]
    fn the_quotes_surround_the_path_only() {
        assert_eq!(
            select_argument(r"D:\Klipy\mój film.mp4"),
            "/select,\"D:\\Klipy\\mój film.mp4\""
        );
    }

    #[test]
    fn paths_that_could_break_the_argument_are_refused() {
        assert!(is_revealable(r"D:\Klipy\a.mp4"));
        assert!(!is_revealable(""));
        assert!(!is_revealable("D:\\a\"b.mp4"));
        assert!(!is_revealable("D:\\a\nb.mp4"));
    }
}
