use super::session_identity::WindowTrackingCandidate;
use crate::lifecycle_detection::{
    executable_stem, executable_tokens, has_lifecycle_filename_marker, has_lifecycle_title_marker,
    is_standalone_uninstaller, is_version_like, is_versioned_build,
};

// Sorted for binary search across live sampling, imported facts and classification.
// Window titles and process-name heuristics need context and stay out of this list.
const EXCLUDED_EXECUTABLE_STEMS: &[&str] = &[
    "applicationframehost",
    "consent",
    "control",
    "csrss",
    "ctfmon",
    "dllhost",
    "dwm",
    "fontdrvhost",
    "gameinputsvc",
    "hrupdate",
    "lockapp",
    "logonui",
    "lsass",
    "mmc",
    "msiexec",
    "openwith",
    "pickerhost",
    "regedit",
    "runtimebroker",
    "searchapp",
    "searchhost",
    "searchindexer",
    "securityhealthsystray",
    "services",
    "shellexperiencehost",
    "shellhost",
    "sihost",
    "smartscreen",
    "smss",
    "startmenuexperiencehost",
    "svchost",
    "system",
    "taskhostw",
    "taskmgr",
    "textinputhost",
    "un",
    "un_a",
    "unins",
    "unins000",
    "uninstall",
    "userinit",
    "usoclient",
    "wininit",
    "winlogon",
    "wuauclt",
];

pub(crate) fn is_excluded_executable(canonical_name: &str) -> bool {
    let name = canonical_name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default();
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    stem.is_empty() || EXCLUDED_EXECUTABLE_STEMS.binary_search(&stem).is_ok()
}

pub fn should_track(exe_name: &str) -> bool {
    let lower_name = crate::classification::canonical_exe(exe_name);
    if is_excluded_executable(&lower_name) {
        return false;
    }

    if is_likely_system_process(&lower_name) {
        return false;
    }

    if is_temporary_executable_process(&lower_name) {
        return false;
    }

    let filename = lower_name.rsplit(['\\', '/']).next().unwrap_or_default();
    // The added filename rules apply at sampling time. Existing activity
    // facts still use the historical read model's filters.
    if is_lifecycle_utility_process(&lower_name)
        || is_chinese_lifecycle_filename(executable_stem(filename))
        || is_douyin_download_installer(filename)
    {
        return false;
    }

    true
}

pub(super) fn is_trackable_explorer_window(window: WindowTrackingCandidate<'_>) -> bool {
    if window.exe_name.to_lowercase() != "explorer.exe" {
        return true;
    }

    matches!(
        window.window_class.to_lowercase().as_str(),
        "cabinetwclass" | "explorewclass"
    )
}

pub(super) fn is_desktop_shell_window(window: WindowTrackingCandidate<'_>) -> bool {
    let lower_name = window.exe_name.to_lowercase();
    let has_title = !window.title.trim().is_empty();
    if !has_title
        && matches!(
            lower_name.as_str(),
            "ui32.exe" | "wallpaper32.exe" | "wallpaper64.exe" | "wallpaperengine.exe"
        )
    {
        return true;
    }

    matches!(
        window.window_class.to_lowercase().as_str(),
        "progman"
            | "workerw"
            | "shelldll_defview"
            | "syslistview32"
            | "shell_traywnd"
            | "shell_secondarytraywnd"
    )
}

pub(super) fn is_lifecycle_utility_window(window: WindowTrackingCandidate<'_>) -> bool {
    let filename = crate::classification::canonical_exe(window.exe_name);
    let stem = executable_stem(filename.rsplit(['\\', '/']).next().unwrap_or_default());
    // The supplemental rules cannot override the versioned-package check.
    if is_versioned_build(executable_stem(&filename)) && has_lifecycle_metadata_signal(window.title)
    {
        return true;
    }
    let mut tokens = executable_tokens(stem);
    let installer_name = tokens.clone().any(is_lifecycle_title_candidate);
    let downloader_name = tokens.any(|token| token == "stub" || token.ends_with("downloader"));
    if !(installer_name || downloader_name) || is_standalone_uninstaller(stem) {
        return false;
    }

    // A download's name may itself end in e.g. "Installer" or "Setup Wizard".
    let title = window.title.trim().to_ascii_lowercase();
    has_lifecycle_dialog_prefix(&title) || (installer_name && has_lifecycle_dialog_label(&title))
}

fn is_lifecycle_title_candidate(token: &str) -> bool {
    token == "bootstrapper"
        || [
            "setup",
            "installer",
            "uninstaller",
            "updater",
            "bootstrapper",
        ]
        .iter()
        .any(|suffix| {
            token
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.len() >= 2)
        })
}

fn has_lifecycle_dialog_label(title: &str) -> bool {
    matches!(title, "setup" | "installer" | "uninstaller" | "updater")
        || [
            " setup",
            " installer",
            " uninstaller",
            " updater",
            "setup wizard",
            "installation wizard",
            "uninstall wizard",
            "update wizard",
            "安装向导",
            "安装程序",
            "卸载程序",
            "更新程序",
            " 安装",
            " 卸载",
        ]
        .iter()
        .any(|suffix| title.ends_with(suffix))
}

fn has_lifecycle_dialog_prefix(title: &str) -> bool {
    [
        "setup - ",
        "install - ",
        "uninstall - ",
        "安装 - ",
        "卸载 - ",
        "安装程序 - ",
        "卸载程序 - ",
    ]
    .iter()
    .any(|prefix| title.starts_with(prefix))
}

fn is_lifecycle_utility_process(lower_name: &str) -> bool {
    let stem = executable_stem(lower_name.trim().trim_matches('"'));
    has_lifecycle_filename_marker(stem) && !is_standalone_uninstaller(stem)
}

fn is_temporary_executable_process(lower_name: &str) -> bool {
    lower_name.trim().trim_matches('"').ends_with(".tmp")
}

fn is_chinese_lifecycle_filename(stem: &str) -> bool {
    ["安装包", "安装程序", "卸载程序", "更新程序"]
        .iter()
        .filter_map(|marker| stem.rsplit_once(marker))
        .any(|(_, tail)| {
            tail.is_empty()
                || (tail.starts_with(['-', '_', '.', ' '])
                    && executable_tokens(tail).all(|token| {
                        is_version_like(token)
                            || matches!(
                                token,
                                "win"
                                    | "win32"
                                    | "windows"
                                    | "x64"
                                    | "x86"
                                    | "amd64"
                                    | "arm64"
                                    | "ia32"
                            )
                    }))
        })
}

// Keep this rule tied to the observed installer naming scheme. Downloaders
// from other vendors can be standalone apps even with version and build tags.
fn is_douyin_download_installer(filename: &str) -> bool {
    let Some(package) = filename
        .strip_prefix("douyin-downloader-")
        .and_then(|name| name.strip_suffix(".exe"))
    else {
        return false;
    };
    let Some((version, distribution)) = package.split_once("-win32-") else {
        return false;
    };
    let Some((architecture, channel_id)) = distribution.split_once("-douyincold-wid-") else {
        return false;
    };

    version.starts_with('v')
        && version.contains('.')
        && is_version_like(version)
        && matches!(architecture, "ia32" | "x64" | "arm64")
        && !channel_id.is_empty()
        && channel_id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn has_lifecycle_metadata_signal(value: &str) -> bool {
    has_lifecycle_title_marker(value)
        || ["瀹夎", "鍗歌浇", "鏇存柊", "缁存姢宸ュ叿"]
            .iter()
            .any(|marker| value.contains(marker))
}

fn is_likely_system_process(lower_name: &str) -> bool {
    (lower_name.starts_with("search") && lower_name.ends_with(".exe"))
        || (lower_name.ends_with("host.exe")
            && (lower_name.contains("experience")
                || lower_name.contains("runtime")
                || lower_name.contains("task")
                || lower_name.contains("applicationframe")
                || lower_name.contains("textinput")
                || lower_name.contains("fontdrv")))
        || lower_name.ends_with("broker.exe")
        || lower_name.ends_with("systray.exe")
}

#[cfg(test)]
mod tests {
    use super::should_track;
    use crate::activity_read_model::should_track_activity_fact;
    use crate::classification::{is_classifiable_app, ClassificationSnapshot};
    use crate::tracking::{is_trackable_window, WindowTrackingCandidate};

    #[test]
    fn excluded_processes_stay_out_of_sampling_reports_and_classification() {
        assert!(super::EXCLUDED_EXECUTABLE_STEMS.is_sorted());
        let snapshot = ClassificationSnapshot::default();
        for stem in super::EXCLUDED_EXECUTABLE_STEMS {
            for name in [
                stem.to_string(),
                format!("  \"{}.EXE\" ", stem.to_uppercase()),
                format!(r"C:\Windows\System32\{stem}.exe"),
            ] {
                assert!(!should_track(&name), "{name}");
                assert!(!should_track_activity_fact(&name, "App", ""), "{name}");
                assert!(!is_classifiable_app(&name), "{name}");
                assert!(snapshot.tracked_app_owner(&name).is_none(), "{name}");
            }
        }
        for name in [
            "csrss-helper.exe",
            r"C:\Apps\csrss.exe\editor.exe",
            "msiexec-tools.exe",
            "explorer.exe",
            "WindowsTerminal.exe",
            "conhost.exe",
            "chromium.exe",
            "obsidian-1.15.1.exe",
            "hipslog.exe",
        ] {
            assert!(should_track(name), "{name}");
            assert!(should_track_activity_fact(name, "App", ""), "{name}");
            assert!(is_classifiable_app(name), "{name}");
            assert!(snapshot.tracked_app_owner(name).is_some(), "{name}");
        }
    }

    #[test]
    fn foreground_identity_distinguishes_windows_sharing_an_executable() {
        for (exe, class, title, foreground) in [
            ("explorer.exe", "CabinetWClass", "Folder", true),
            ("explorer.exe", "ExploreWClass", "", true),
            ("explorer.exe", "WorkerW", "Desktop", false),
            ("explorer.exe", "Progman", "", false),
            ("wallpaper64.exe", "Other", "", false),
            ("wallpaper64.exe", "Other", "Preferences", true),
            ("reader.exe", "WorkerW", "Desktop", false),
        ] {
            for name in [exe.to_owned(), exe.to_ascii_uppercase()] {
                for class_name in [class.to_owned(), class.to_ascii_lowercase()] {
                    for afk in [false, true] {
                        let window = WindowTrackingCandidate::from_window_fields(
                            &name,
                            title,
                            &class_name,
                            afk,
                        );
                        assert_eq!(
                            is_trackable_window(Some(window)),
                            foreground && !afk,
                            "{name} {class_name} {title:?} afk={afk}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn foreground_process_filters_preserve_the_boundary_across_ascii_case() {
        for (exe, trackable) in [
            ("hrupdate.exe", false),
            ("openwith.exe", false),
            ("tool-setup.exe", false),
            ("package-3.4.tmp", false),
            ("geek-uninstaller.exe", true),
            ("reader.exe", true),
        ] {
            for i in 0..exe.len() {
                let mut name = exe.to_owned();
                name[i..].make_ascii_uppercase();
                assert_eq!(should_track(&name), trackable, "{name}");
            }
        }
    }

    #[test]
    fn douyin_download_installer_is_skipped_even_with_only_a_brand_title() {
        let installer = "douyin-downloader-v8.7.0-win32-ia32-douyincold-wid-ab12cd34ef.exe";
        let title = "【抖音】记录美好生活";
        for name in [installer.to_owned(), installer.to_ascii_uppercase()] {
            let window = WindowTrackingCandidate::from_window_fields(
                &name,
                title,
                "Chrome_WidgetWin_1",
                false,
            );
            assert!(!is_trackable_window(Some(window)), "{name}");
            assert!(should_track_activity_fact(&name, "抖音", title), "{name}");
            assert!(is_classifiable_app(&name), "{name}");
        }

        for name in [
            "douyin.exe",
            "douyin-downloader.exe",
            "video-downloader-v8.7.0-win32-ia32-douyincold-wid-ab12cd34ef.exe",
            "douyin-downloader-v8.7.0-win32-ia32-portable.exe",
        ] {
            assert!(should_track(name), "{name}");
        }
    }

    #[test]
    fn foreground_recognizes_additional_installers_without_excluding_regular_tools() {
        for (exe, title, trackable) in [
            ("Reader安装包-1.2.3.exe", "Reader", false),
            ("Reader卸载程序.exe", "Reader", false),
            ("Reader更新程序.exe", "Reader", false),
            ("ChromeSetup.exe", "Google Chrome Installer", false),
            (
                "VSCodeUserSetup-x64-1.95.exe",
                "Setup - Microsoft Visual Studio Code (User)",
                false,
            ),
            ("Reader-bootstrapper.exe", "Reader Setup Wizard", false),
            ("Reader-download-stub.exe", "安装程序 - Reader", false),
            ("Reader-downloader.exe", "安装 - Reader", false),
            ("Reader安装包管理器.exe", "Reader 安装包管理器", true),
            ("Reader安装包-管理器.exe", "Reader 安装包管理器", true),
            ("Reader安装包-portable.exe", "Reader Portable", true),
            ("ReaderSetup.exe", "Reader Documents", true),
            ("Reader-downloader.exe", "Reader Downloads", true),
            (
                "VideoDownloader-v3.2-win32-x64.exe",
                "Video downloads",
                true,
            ),
            ("Video-Downloader.exe", "Windows 安装教程", true),
            ("Video-Downloader.exe", "Installation guide", true),
            ("Geek-Uninstaller.exe", "Geek Uninstaller", true),
            ("7-ZipPortable.exe", "7-Zip", true),
            ("EpicGamesLauncher.exe", "Epic Games Launcher", true),
            ("Chrome.exe", "Installing Windows", true),
        ] {
            let window = WindowTrackingCandidate::from_window_fields(exe, title, "Window", false);
            assert_eq!(
                is_trackable_window(Some(window)),
                trackable,
                "{exe} / {title}"
            );
        }
    }

    #[test]
    fn installer_title_detection_keeps_existing_versioned_setup_coverage() {
        let window = WindowTrackingCandidate::from_window_fields(
            "Reader-bootstrapper-v1.2.3-x64.exe",
            "Installation",
            "Window",
            false,
        );
        assert!(!is_trackable_window(Some(window)));
    }

    #[test]
    fn installer_title_detection_preserves_ordinary_downloader_activity() {
        for title in [
            "Updating download queue",
            "正在更新下载列表",
            "Installing browser extension",
            "Windows Setup Wizard",
            "Chrome Installer",
        ] {
            let window = WindowTrackingCandidate::from_window_fields(
                "VideoDownloader.exe",
                title,
                "Window",
                false,
            );
            assert!(is_trackable_window(Some(window)), "{title}");
        }
    }

    #[test]
    fn application_frame_host_remains_untrackable() {
        assert!(!should_track("ApplicationFrameHost.exe"));
        assert!(!should_track("applicationframehost.exe"));
        assert!(should_track("WinStore.App.exe"));
    }
}
