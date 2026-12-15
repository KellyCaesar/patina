pub(crate) const LIFECYCLE_MARKERS: &[&str] = &[
    "setup",
    "install",
    "installer",
    "uninstall",
    "uninstaller",
    "unins",
    "unins000",
    "update",
    "updater",
    "upgrade",
    "remove",
    "maintenance",
    "maintenancetool",
];

const LIFECYCLE_BUILD_TOKENS: &[&str] = &[
    "win", "windows", "x64", "x86", "amd64", "arm64", "ia32", "portable", "release", "latest",
    "beta", "alpha", "nightly", "stable", "desktop", "app",
];

const ADDITIONAL_LIFECYCLE_TITLE_MARKERS: &[&str] = &[
    "installation",
    "installing",
    "uninstallation",
    "uninstalling",
    "updating",
];

pub(crate) fn executable_stem(name: &str) -> &str {
    name.strip_suffix(".exe").unwrap_or(name)
}

pub(crate) fn executable_tokens(stem: &str) -> impl Iterator<Item = &str> + Clone {
    stem.split(|ch: char| ch == '-' || ch == '_' || ch == '.' || ch.is_whitespace())
        .filter(|token| !token.is_empty())
}

pub(crate) fn has_lifecycle_filename_marker(stem: &str) -> bool {
    let mut tokens = executable_tokens(stem);
    LIFECYCLE_MARKERS.contains(&stem)
        || (tokens.clone().take(2).count() == 2
            && tokens.any(|token| LIFECYCLE_MARKERS.contains(&token)))
}

pub(crate) fn has_lifecycle_title_marker(value: &str) -> bool {
    ["安装", "卸载", "更新", "维护工具"]
        .iter()
        .any(|marker| value.contains(marker))
        || value
            .to_ascii_lowercase()
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|token| {
                LIFECYCLE_MARKERS.contains(&token)
                    || ADDITIONAL_LIFECYCLE_TITLE_MARKERS.contains(&token)
            })
}

pub(crate) fn is_version_like(token: &str) -> bool {
    let raw = token.strip_prefix('v').unwrap_or(token);
    if raw.is_empty() {
        return false;
    }
    if raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }

    let mut segments = 0;
    for segment in raw.split('.') {
        if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        segments += 1;
    }
    (2..=6).contains(&segments)
}

pub(crate) fn is_versioned_build(stem: &str) -> bool {
    let mut tokens = executable_tokens(stem);
    tokens.clone().any(is_version_like)
        && tokens.any(|token| LIFECYCLE_BUILD_TOKENS.contains(&token))
}

pub(crate) fn is_standalone_uninstaller(stem: &str) -> bool {
    let compact: String = stem
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect();
    matches!(
        compact.as_str(),
        "geek"
            | "geekuninstaller"
            | "revouninstaller"
            | "revouninstallerpro"
            | "iobituninstaller"
            | "hibituninstaller"
            | "bcuninstaller"
            | "bulkcrapuninstaller"
            | "uninstalr"
    )
}
