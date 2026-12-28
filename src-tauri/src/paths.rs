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

        #[cfg(windows)]
        {
            if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
                for relative in [
                    ".local\\bin",
                    "bin",
                    ".cargo\\bin",
                    "scoop\\shims",
                    "AppData\\Local\\Android\\Sdk\\platform-tools",
                ] {
                    extras.push(home.join(relative));
                }
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
                // Winget installs platform-tools shims here, and the official
                // Coder Windows installer places the CLI in Programs\coder.
                extras.push(local.join("Microsoft").join("WinGet").join("Links"));
                extras.push(local.join("Android").join("Sdk").join("platform-tools"));
                extras.push(local.join("Programs").join("coder"));
            }
        }

        #[cfg(not(windows))]
        {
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

    #[cfg(not(windows))]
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

    #[cfg(windows)]
    #[test]
    fn includes_platform_tools_and_coder_install_directories() {
        let path = search_path();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local = local.to_string_lossy();
            assert!(
                path.to_lowercase()
                    .contains(&format!("{local}\\Android\\Sdk\\platform-tools").to_lowercase()),
                "{path}"
            );
            assert!(
                path.to_lowercase()
                    .contains(&format!("{local}\\Programs\\coder").to_lowercase()),
                "{path}"
            );
        }
        if let Some(home) = std::env::var_os("USERPROFILE") {
            assert!(
                path.to_lowercase()
                    .contains(&format!("{}\\bin", home.to_string_lossy()).to_lowercase()),
                "{path}"
            );
        }
    }
}
