use serde::{Deserialize, Serialize};

/// Semantic file/directory category driving chart colors and breakdown badges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileCategory {
    Code,
    Media,
    Archives,
    Apps,
    Caches,
    AiData,
    System,
    #[default]
    Other,
}

impl FileCategory {
    /// Human-readable display label (English UI).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Code => "Code & Dev",
            Self::Media => "Media",
            Self::Archives => "Archives",
            Self::Apps => "Applications",
            Self::Caches => "Caches & Logs",
            Self::AiData => "AI & Data",
            Self::System => "System",
            Self::Other => "Other",
        }
    }
}

/// Classifies a regular file by its file name / extension.
#[must_use]
pub fn classify_file(name: &str) -> FileCategory {
    let ext = name
        .rsplit_once('.')
        .map_or_default(|(_, e)| e.to_ascii_lowercase());

    match ext.as_str() {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "swift" | "c" | "cc" | "cpp" | "h"
        | "hpp" | "m" | "mm" | "java" | "kt" | "rb" | "php" | "toml" | "yaml" | "yml" | "json"
        | "md" | "html" | "css" | "scss" | "sql" | "sh" | "zsh" | "rlib" | "rmeta" | "o" | "a"
        | "dsym" => FileCategory::Code,

        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "mp3" | "wav" | "flac" | "aac" | "m4a"
        | "ogg" | "png" | "jpg" | "jpeg" | "webp" | "heic" | "gif" | "svg" | "psd" | "raw"
        | "dng" | "tiff" | "tif" | "bmp" | "pdf" | "exr" => FileCategory::Media,

        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "dmg" | "iso"
        | "pkg" | "ipa" | "apk" | "whl" | "jar" | "deb" | "rpm" => FileCategory::Archives,

        "app" | "dylib" | "so" | "dll" | "exe" | "framework" | "kext" | "bundle" | "wasm" => {
            FileCategory::Apps
        }

        "log" | "tmp" | "cache" | "bak" | "swp" => FileCategory::Caches,

        "gguf" | "safetensors" | "onnx" | "pt" | "pth" | "ckpt" | "bin" | "parquet" | "arrow"
        | "sqlite" | "sqlite3" | "db" | "mlmodel" | "mlpackage" | "rawdisk" | "qcow2" | "vmdk" => {
            FileCategory::AiData
        }

        "plist" | "car" | "nib" | "storyboardc" | "strings" => FileCategory::System,

        _ => FileCategory::Other,
    }
}

/// Classifies a directory by well-known names when direct file majority is unavailable.
#[must_use]
pub fn classify_dir(name: &str) -> FileCategory {
    let is_bundle = std::path::Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("app") || e.eq_ignore_ascii_case("framework"));
    if is_bundle || name == "Applications" {
        return FileCategory::Apps;
    }
    match name {
        "node_modules" | "target" | ".git" | ".venv" | "venv" | "src" | "DerivedData" => {
            FileCategory::Code
        }
        "Caches" | "Logs" | ".cache" | ".npm" | ".pnpm-store" | "Homebrew" => FileCategory::Caches,
        ".ollama" | "huggingface" | ".lmstudio" | "Docker" | "OrbStack" => FileCategory::AiData,
        "Movies" | "Pictures" | "Music" | "Photos Library.photoslibrary" => FileCategory::Media,
        "System" | "Library" | "usr" | "private" | "var" | "sbin" => FileCategory::System,
        _ => FileCategory::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_file_extensions() {
        assert_eq!(classify_file("main.rs"), FileCategory::Code);
        assert_eq!(classify_file("App.dSYM"), FileCategory::Code);
        assert_eq!(classify_file("llama-3.gguf"), FileCategory::AiData);
        assert_eq!(classify_file("demo.MP4"), FileCategory::Media);
        assert_eq!(classify_file("backup.tar.zst"), FileCategory::Archives);
        assert_eq!(classify_file("unknown_blob"), FileCategory::Other);
    }

    #[test]
    fn test_classify_dir_names() {
        assert_eq!(classify_dir("Xcode.app"), FileCategory::Apps);
        assert_eq!(classify_dir("node_modules"), FileCategory::Code);
        assert_eq!(classify_dir(".ollama"), FileCategory::AiData);
        assert_eq!(classify_dir("Caches"), FileCategory::Caches);
    }
}
