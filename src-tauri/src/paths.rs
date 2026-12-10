use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::OnceLock;

/// PATH handed to every child process.
///
/// A desktop launch (tray, launcher, .desktop) does not always inherit the
/// shell PATH where `coder`, `adb` or the Android SDK live, so the usual
/// locations are appended once, without duplicates.
pub fn search_path() -> &'static str {
    static VALUE: OnceLock<String> = OnceLock::new();

    VALUE.get_or_init(|| {
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut dirs: Vec<PathBuf> = Vec::new();

        let current = std::env::var_os("PATH").unwrap_or_default();
        for dir in std::env::split_paths(&current) {
            if seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }

        let mut extras: Vec<PathBuf> = Vec::new();
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            for relative in [
                ".local/bin",
                "bin",
                ".cargo/bin",
                ".nix-profile/bin",
                "Android/Sdk/platform-tools",
            ] {
                extras.push(home.join(relative));
            }
        }
        for absolute in [
            "/usr/local/bin",
            "/snap/bin",
            "/opt/homebrew/bin",
            "/nix/var/nix/profiles/default/bin",
        ] {
            extras.push(PathBuf::from(absolute));
        }

        for dir in extras {
            if seen.insert(dir.clone()) {
                dirs.push(dir);
            }
        }

        std::env::join_paths(dirs)
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::search_path;

    #[test]
    fn keeps_system_directories_and_home_bin() {
        let path = search_path();
        assert!(path.contains("/usr/local/bin"), "{path}");
        if let Some(home) = std::env::var_os("HOME") {
            assert!(
                path.contains(&format!("{}/.local/bin", home.to_string_lossy())),
                "{path}"
            );
        }
    }
}
