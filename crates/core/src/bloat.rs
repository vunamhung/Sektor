use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bloat_rules::match_rule;
use crate::tree::{NodeId, NodeKind, ScanTree};

/// Risk rating indicating how safely a detected item can be reclaimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BloatSafety {
    Safe,
    Caution,
    Review,
}

impl BloatSafety {
    /// Human-readable label for UI badges.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Safe => "Safe",
            Self::Caution => "Caution",
            Self::Review => "Review",
        }
    }
}

/// High-level developer & AI storage bloat category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BloatCategory {
    NodeJs,
    XcodeApple,
    RustCargo,
    DockerVm,
    AiModels,
    Python,
    PackageCaches,
    LargeDownloads,
}

impl BloatCategory {
    /// Human-readable label for UI grouping.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NodeJs => "Node.js & JS",
            Self::XcodeApple => "Xcode & Apple",
            Self::RustCargo => "Rust & Cargo",
            Self::DockerVm => "Docker & VMs",
            Self::AiModels => "AI Models & Weights",
            Self::Python => "Python Environments",
            Self::PackageCaches => "Package Caches",
            Self::LargeDownloads => "Large Downloads",
        }
    }
}

/// One reclaimable cache, build artifact, or AI weight store found in a [`ScanTree`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BloatFinding {
    pub node_id: NodeId,
    pub category: BloatCategory,
    pub safety: BloatSafety,
    pub rule_name: String,
    pub reclaimable_bytes: u64,
    pub path: PathBuf,
    pub relative_path: String,
}

/// Scans `tree` in a single non-overlapping top-down pass for reclaimable dev & AI bloat.
#[must_use]
pub fn detect_bloat(tree: &ScanTree) -> Vec<BloatFinding> {
    let mut findings = Vec::new();
    let mut stack = vec![tree.root_id()];

    while let Some(id) = stack.pop() {
        let Some(node) = tree.node(id) else {
            continue;
        };
        if node.deleted || node.physical_size == 0 {
            continue;
        }
        if id != tree.root_id()
            && let Some((category, safety, rule_name)) = match_rule(tree, id)
        {
            findings.push(BloatFinding {
                node_id: id,
                category,
                safety,
                rule_name: rule_name.to_owned(),
                reclaimable_bytes: node.physical_size,
                path: tree.full_path(id),
                relative_path: tree.relative_path(id),
            });
            continue;
        }
        if node.kind == NodeKind::Directory {
            for child_id in tree.child_ids(id) {
                stack.push(child_id);
            }
        }
    }

    findings.sort_by_key(|a| std::cmp::Reverse(a.reclaimable_bytes));
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::ScanStats;
    use crate::tree_pack::{RawTreeNode, pack_tree};

    fn file(name: &str, size: u64) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind: NodeKind::File,
            physical_size: size,
            logical_size: size,
            modified_epoch: 0,
            permission_denied: false,
            cloud_dataless: false,
            children: vec![],
        }
    }

    fn dir(name: &str, children: Vec<RawTreeNode>) -> RawTreeNode {
        RawTreeNode {
            name: name.to_owned(),
            kind: NodeKind::Directory,
            physical_size: 0,
            logical_size: 0,
            modified_epoch: 0,
            permission_denied: false,
            cloud_dataless: false,
            children,
        }
    }

    #[test]
    fn test_detect_bloat_deduplicates_nested_node_modules_and_requires_cargo_toml() {
        let root = dir(
            "work",
            vec![
                file("Cargo.toml", 100),
                dir("target", vec![file("debug.rlib", 40_000)]),
                dir(
                    "node_modules",
                    vec![dir("node_modules", vec![file("index.js", 20_000)])],
                ),
            ],
        );
        let tree = pack_tree(PathBuf::from("/Users/dev/work"), root, ScanStats::default());
        let findings = detect_bloat(&tree);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].rule_name, "Cargo Build target/");
        assert_eq!(findings[1].rule_name, "node_modules");
        assert_eq!(findings[1].reclaimable_bytes, 20_000);
    }

    #[test]
    fn test_detect_bloat_yarn_berry_safety_and_target_without_cargo_toml() {
        let root = dir(
            "app",
            vec![
                dir("target", vec![file("data.bin", 30_000)]),
                dir(
                    ".yarn",
                    vec![
                        dir("releases", vec![file("yarn-4.cjs", 50_000)]),
                        dir("cache", vec![file("lodash.zip", 15_000)]),
                    ],
                ),
                dir(
                    ".npm",
                    vec![
                        file("custom.conf", 1_000),
                        dir("_cacache", vec![file("index.json", 12_000)]),
                    ],
                ),
            ],
        );
        let tree = pack_tree(PathBuf::from("/Users/dev/app"), root, ScanStats::default());
        let findings = detect_bloat(&tree);
        assert_eq!(findings.len(), 2);
        assert_eq!(findings[0].rule_name, "Yarn Package Cache");
        assert_eq!(findings[0].safety, BloatSafety::Safe);
        assert_eq!(findings[0].relative_path, ".yarn/cache");
        assert_eq!(findings[1].rule_name, "npm Package Cache");
        assert_eq!(findings[1].safety, BloatSafety::Safe);
        assert_eq!(findings[1].relative_path, ".npm/_cacache");
    }

    #[test]
    fn test_detect_bloat_normalizes_windows_paths() {
        let root = dir(".npm", vec![dir("_cacache", vec![file("blob", 8_000)])]);
        let tree = pack_tree(
            PathBuf::from(r"C:\Users\dev\.npm"),
            root,
            ScanStats::default(),
        );
        let findings = detect_bloat(&tree);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule_name, "npm Package Cache");
        assert_eq!(findings[0].safety, BloatSafety::Safe);
    }
}
