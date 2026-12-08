use crate::bloat::{BloatCategory as Cat, BloatSafety as Safety};
use crate::tree::{NodeId, NodeKind, ScanTree};

const LARGE_DOWNLOAD_MIN_BYTES: u64 = 500 * 1_000 * 1_000;
const JS_BUILD_MIN_BYTES: u64 = 50 * 1_000_000;
const MACOS_APP_CACHE_MIN_BYTES: u64 = 100 * 1_000_000;

type RuleHit = (Cat, Safety, &'static str);

/// Evaluates deterministic developer & AI bloat rules against a single node.
pub(crate) fn match_rule(tree: &ScanTree, id: NodeId) -> Option<RuleHit> {
    let node = tree.node(id)?;
    let name = tree.name(id);
    match node.kind {
        NodeKind::Directory => match_dir_rule(tree, id, name, node.physical_size),
        NodeKind::File => match_file_rule(tree, id, name, node.physical_size),
        NodeKind::Symlink | NodeKind::Other => None,
    }
}

fn match_file_rule(tree: &ScanTree, id: NodeId, name: &str, physical_size: u64) -> Option<RuleHit> {
    let is_vm_ext = std::path::Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("qcow2") || e.eq_ignore_ascii_case("vmdk"));
    if name == "Docker.raw" || is_vm_ext {
        let full = full_path_normalized(tree, id);
        if full.contains("Docker") || full.contains("OrbStack") {
            return Some((Cat::DockerVm, Safety::Review, "Container VM Disk Image"));
        }
    }
    if physical_size >= LARGE_DOWNLOAD_MIN_BYTES
        && is_archive_name(name)
        && full_path_normalized(tree, id).contains("/Downloads/")
    {
        return Some((
            Cat::LargeDownloads,
            Safety::Review,
            "Large Archive in Downloads (>500 MB)",
        ));
    }
    None
}

fn match_dir_rule(tree: &ScanTree, id: NodeId, name: &str, physical_size: u64) -> Option<RuleHit> {
    match_project_dir_rule(tree, id, name, physical_size)
        .or_else(|| match_path_dir_rule(tree, id, name))
        .or_else(|| {
            (physical_size >= MACOS_APP_CACHE_MIN_BYTES && is_direct_library_cache_child(tree, id))
                .then_some((Cat::PackageCaches, Safety::Safe, "macOS App Cache"))
        })
}

fn match_project_dir_rule(
    tree: &ScanTree,
    id: NodeId,
    name: &str,
    physical_size: u64,
) -> Option<RuleHit> {
    match name {
        "node_modules" => Some((Cat::NodeJs, Safety::Caution, "node_modules")),
        ".pnpm-store" => Some((Cat::PackageCaches, Safety::Safe, "JS Package Manager Cache")),
        ".next" | ".nuxt" | ".turbo" if has_sibling_named(tree, id, "package.json") => {
            Some((Cat::NodeJs, Safety::Safe, "JS Framework Build Cache"))
        }
        "dist" | "build"
            if physical_size >= JS_BUILD_MIN_BYTES
                && has_sibling_named(tree, id, "package.json") =>
        {
            Some((Cat::NodeJs, Safety::Caution, "JS Build Output"))
        }
        "Pods" if has_sibling_named(tree, id, "Podfile") => {
            Some((Cat::XcodeApple, Safety::Caution, "CocoaPods Dependencies"))
        }
        ".venv" | "venv" => Some((Cat::Python, Safety::Caution, "Python Virtual Environment")),
        "target" if has_sibling_named(tree, id, "Cargo.toml") => {
            Some((Cat::RustCargo, Safety::Caution, "Cargo Build target/"))
        }
        _ => None,
    }
}

fn match_path_dir_rule(tree: &ScanTree, id: NodeId, name: &str) -> Option<RuleHit> {
    match name {
        "DerivedData" if full_path_normalized(tree, id).contains("Developer/Xcode") => {
            Some((Cat::XcodeApple, Safety::Safe, "Xcode DerivedData"))
        }
        "iOS DeviceSupport" | "watchOS DeviceSupport"
            if full_path_normalized(tree, id).contains("Developer/Xcode") =>
        {
            Some((Cat::XcodeApple, Safety::Caution, "Xcode DeviceSupport"))
        }
        "Caches" if full_path_normalized(tree, id).contains("CoreSimulator") => {
            Some((Cat::XcodeApple, Safety::Safe, "CoreSimulator Caches"))
        }
        "Homebrew" if full_path_normalized(tree, id).contains("Library/Caches") => {
            Some((Cat::PackageCaches, Safety::Safe, "Homebrew Download Cache"))
        }
        "_cacache" if full_path_normalized(tree, id).contains("/.npm/") => {
            Some((Cat::PackageCaches, Safety::Safe, "npm Package Cache"))
        }
        "caches" if full_path_normalized(tree, id).contains("/.gradle/") => {
            Some((Cat::PackageCaches, Safety::Safe, "Gradle Cache"))
        }
        "repository" if full_path_normalized(tree, id).contains("/.m2/") => {
            Some((Cat::PackageCaches, Safety::Safe, "Maven Repository Cache"))
        }
        "toolchains" if full_path_normalized(tree, id).contains("/.rustup/") => {
            Some((Cat::RustCargo, Safety::Review, "Rustup Toolchains"))
        }
        "versions" if full_path_normalized(tree, id).contains("/.nvm/") => {
            Some((Cat::NodeJs, Safety::Review, "NVM Node Versions"))
        }
        "pip" | "uv" => {
            let full = full_path_normalized(tree, id);
            (full.contains(".cache") || full.contains("Library/Caches")).then_some((
                Cat::PackageCaches,
                Safety::Safe,
                "Python Package Cache",
            ))
        }
        "cache" => match_cache_dir_rule(&full_path_normalized(tree, id)),
        "models" => {
            let full = full_path_normalized(tree, id);
            (full.contains(".ollama") || full.contains(".lmstudio")).then_some((
                Cat::AiModels,
                Safety::Review,
                "Local LLM Weights",
            ))
        }
        "huggingface" if full_path_normalized(tree, id).contains(".cache") => {
            Some((Cat::AiModels, Safety::Review, "HuggingFace Model Cache"))
        }
        "OrbStack" if full_path_normalized(tree, id).contains("Library/Group Containers") => {
            Some((Cat::DockerVm, Safety::Review, "OrbStack VM Data"))
        }
        _ => None,
    }
}

fn match_cache_dir_rule(full: &str) -> Option<RuleHit> {
    if full.contains(".cargo/registry") {
        Some((Cat::RustCargo, Safety::Safe, "Cargo Registry Cache"))
    } else if full.contains("/.yarn/") || full.contains("Library/Caches/Yarn") {
        Some((Cat::PackageCaches, Safety::Safe, "Yarn Package Cache"))
    } else {
        None
    }
}

fn full_path_normalized(tree: &ScanTree, id: NodeId) -> String {
    tree.full_path(id).to_string_lossy().replace('\\', "/")
}

fn has_sibling_named(tree: &ScanTree, id: NodeId, sibling_name: &str) -> bool {
    let Some(parent) = tree.node(id).and_then(|n| n.parent) else {
        return false;
    };
    tree.child_ids(parent)
        .any(|cid| tree.node(cid).is_some_and(|n| !n.deleted) && tree.name(cid) == sibling_name)
}

fn is_direct_library_cache_child(tree: &ScanTree, id: NodeId) -> bool {
    let Some(parent_id) = tree.node(id).and_then(|n| n.parent) else {
        return false;
    };
    if tree.name(parent_id) != "Caches" {
        return false;
    }
    match tree.node(parent_id).and_then(|n| n.parent) {
        Some(grandparent_id) => tree.name(grandparent_id) == "Library",
        None => tree
            .root_path
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == "Library"),
    }
}

fn is_archive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".dmg", ".zip", ".iso", ".pkg", ".tar.gz", ".tgz", ".7z"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}
