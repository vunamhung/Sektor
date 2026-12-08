use crate::bloat::{BloatCategory, BloatSafety};
use crate::tree::{NodeId, NodeKind, ScanTree};

const LARGE_DOWNLOAD_MIN_BYTES: u64 = 500 * 1_000 * 1_000;

/// Evaluates deterministic developer & AI bloat rules against a single node.
pub(crate) fn match_rule(
    tree: &ScanTree,
    id: NodeId,
) -> Option<(BloatCategory, BloatSafety, &'static str)> {
    let node = tree.node(id)?;
    let name = tree.name(id);
    match node.kind {
        NodeKind::Directory => match_dir_rule(tree, id, name),
        NodeKind::File => match_file_rule(tree, id, name, node.physical_size),
        NodeKind::Symlink | NodeKind::Other => None,
    }
}

fn match_file_rule(
    tree: &ScanTree,
    id: NodeId,
    name: &str,
    physical_size: u64,
) -> Option<(BloatCategory, BloatSafety, &'static str)> {
    let is_vm_ext = std::path::Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("qcow2") || e.eq_ignore_ascii_case("vmdk"));
    if name == "Docker.raw" || is_vm_ext {
        let full = full_path_normalized(tree, id);
        if full.contains("Docker") || full.contains("OrbStack") {
            return Some((
                BloatCategory::DockerVm,
                BloatSafety::Review,
                "Container VM Disk Image",
            ));
        }
    }
    if physical_size >= LARGE_DOWNLOAD_MIN_BYTES
        && is_archive_name(name)
        && full_path_normalized(tree, id).contains("/Downloads/")
    {
        return Some((
            BloatCategory::LargeDownloads,
            BloatSafety::Review,
            "Large Archive in Downloads (>500 MB)",
        ));
    }
    None
}

fn match_dir_rule(
    tree: &ScanTree,
    id: NodeId,
    name: &str,
) -> Option<(BloatCategory, BloatSafety, &'static str)> {
    match name {
        "node_modules" => Some((BloatCategory::NodeJs, BloatSafety::Caution, "node_modules")),
        ".pnpm-store" => Some((
            BloatCategory::PackageCaches,
            BloatSafety::Safe,
            "JS Package Manager Cache",
        )),
        ".venv" | "venv" => Some((
            BloatCategory::Python,
            BloatSafety::Caution,
            "Python Virtual Environment",
        )),
        "target" if has_sibling_named(tree, id, "Cargo.toml") => Some((
            BloatCategory::RustCargo,
            BloatSafety::Caution,
            "Cargo Build target/",
        )),
        "DerivedData" if full_path_normalized(tree, id).contains("Developer/Xcode") => Some((
            BloatCategory::XcodeApple,
            BloatSafety::Safe,
            "Xcode DerivedData",
        )),
        "iOS DeviceSupport" | "watchOS DeviceSupport"
            if full_path_normalized(tree, id).contains("Developer/Xcode") =>
        {
            Some((
                BloatCategory::XcodeApple,
                BloatSafety::Caution,
                "Xcode DeviceSupport",
            ))
        }
        "Caches" if full_path_normalized(tree, id).contains("CoreSimulator") => Some((
            BloatCategory::XcodeApple,
            BloatSafety::Safe,
            "CoreSimulator Caches",
        )),
        "Homebrew" if full_path_normalized(tree, id).contains("Library/Caches") => Some((
            BloatCategory::PackageCaches,
            BloatSafety::Safe,
            "Homebrew Download Cache",
        )),
        "_cacache" if full_path_normalized(tree, id).contains("/.npm/") => Some((
            BloatCategory::PackageCaches,
            BloatSafety::Safe,
            "npm Package Cache",
        )),
        "pip" | "uv" => {
            let full = full_path_normalized(tree, id);
            (full.contains(".cache") || full.contains("Library/Caches")).then_some((
                BloatCategory::PackageCaches,
                BloatSafety::Safe,
                "Python Package Cache",
            ))
        }
        "cache" => match_cache_dir_rule(&full_path_normalized(tree, id)),
        "models" => {
            let full = full_path_normalized(tree, id);
            (full.contains(".ollama") || full.contains(".lmstudio")).then_some((
                BloatCategory::AiModels,
                BloatSafety::Review,
                "Local LLM Weights",
            ))
        }
        "huggingface" if full_path_normalized(tree, id).contains(".cache") => Some((
            BloatCategory::AiModels,
            BloatSafety::Review,
            "HuggingFace Model Cache",
        )),
        "OrbStack" if full_path_normalized(tree, id).contains("Library/Group Containers") => {
            Some((
                BloatCategory::DockerVm,
                BloatSafety::Review,
                "OrbStack VM Data",
            ))
        }
        _ => None,
    }
}

fn match_cache_dir_rule(full: &str) -> Option<(BloatCategory, BloatSafety, &'static str)> {
    if full.contains(".cargo/registry") {
        Some((
            BloatCategory::RustCargo,
            BloatSafety::Safe,
            "Cargo Registry Cache",
        ))
    } else if full.contains("/.yarn/") || full.contains("Library/Caches/Yarn") {
        Some((
            BloatCategory::PackageCaches,
            BloatSafety::Safe,
            "Yarn Package Cache",
        ))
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

fn is_archive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".dmg", ".zip", ".iso", ".pkg", ".tar.gz", ".tgz", ".7z"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}
