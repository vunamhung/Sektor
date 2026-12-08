use std::path::PathBuf;

use crate::bloat::{BloatCategory as Cat, BloatFinding, BloatSafety as Safety, detect_bloat};
use crate::tree::{NodeKind, ScanStats};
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

fn assert_hits(findings: &[BloatFinding], expected: &[(&str, Cat, Safety, &str)]) {
    let actual: Vec<_> = findings
        .iter()
        .map(|f| {
            (
                f.relative_path.as_str(),
                f.category,
                f.safety,
                f.rule_name.as_str(),
            )
        })
        .collect();
    assert_eq!(actual, expected);
}

#[test]
fn test_detect_bloat_js_frameworks_build_outputs_and_cocoapods() {
    let root = dir(
        "repos",
        vec![
            dir(
                "web",
                vec![
                    file("package.json", 200),
                    dir(".next", vec![file("trace", 10_000)]),
                    dir(".nuxt", vec![file("nitro.mjs", 9_000)]),
                    dir(".turbo", vec![file("cache.tar", 8_000)]),
                    dir("dist", vec![file("bundle.js", 60_000_000)]),
                    dir("build", vec![file("small.js", 10_000_000)]),
                ],
            ),
            dir(
                "mobile",
                vec![
                    file("package.json", 100),
                    dir("build", vec![file("app.bundle", 50_000_000)]),
                ],
            ),
            dir(
                "orphan",
                vec![
                    dir(".next", vec![file("trace", 50_000)]),
                    dir("dist", vec![file("big.bin", 80_000_000)]),
                    dir("Pods", vec![file("pod.a", 50_000)]),
                ],
            ),
            dir(
                "ios",
                vec![
                    file("Podfile", 120),
                    dir("Pods", vec![file("AFNetworking.a", 25_000)]),
                ],
            ),
        ],
    );
    let tree = pack_tree(
        PathBuf::from("/Users/dev/repos"),
        root,
        ScanStats::default(),
    );
    assert_hits(
        &detect_bloat(&tree),
        &[
            ("web/dist", Cat::NodeJs, Safety::Caution, "JS Build Output"),
            (
                "mobile/build",
                Cat::NodeJs,
                Safety::Caution,
                "JS Build Output",
            ),
            (
                "ios/Pods",
                Cat::XcodeApple,
                Safety::Caution,
                "CocoaPods Dependencies",
            ),
            (
                "web/.next",
                Cat::NodeJs,
                Safety::Safe,
                "JS Framework Build Cache",
            ),
            (
                "web/.nuxt",
                Cat::NodeJs,
                Safety::Safe,
                "JS Framework Build Cache",
            ),
            (
                "web/.turbo",
                Cat::NodeJs,
                Safety::Safe,
                "JS Framework Build Cache",
            ),
        ],
    );
}

#[test]
fn test_detect_bloat_gradle_maven_rustup_nvm_and_macos_app_caches() {
    let root = dir(
        "dev",
        vec![
            dir(
                ".gradle",
                vec![
                    file("gradle.properties", 500),
                    dir("caches", vec![file("modules.bin", 40_000)]),
                ],
            ),
            dir(
                ".m2",
                vec![
                    file("settings.xml", 500),
                    dir("repository", vec![file("spring.jar", 35_000)]),
                ],
            ),
            dir(
                ".rustup",
                vec![dir("toolchains", vec![file("rustc", 30_000)])],
            ),
            dir(".nvm", vec![dir("versions", vec![file("node", 25_000)])]),
            dir(
                "Library",
                vec![dir(
                    "Caches",
                    vec![
                        dir("Homebrew", vec![file("curl.bottle", 200_000_000)]),
                        dir(
                            "com.spotify.client",
                            vec![dir("Data", vec![file("track.ogg", 150_000_000)])],
                        ),
                        dir("com.tiny.app", vec![file("small.db", 20_000_000)]),
                    ],
                )],
            ),
        ],
    );
    let tree = pack_tree(PathBuf::from("/Users/dev"), root, ScanStats::default());
    assert_hits(
        &detect_bloat(&tree),
        &[
            (
                "Library/Caches/Homebrew",
                Cat::PackageCaches,
                Safety::Safe,
                "Homebrew Download Cache",
            ),
            (
                "Library/Caches/com.spotify.client",
                Cat::PackageCaches,
                Safety::Safe,
                "macOS App Cache",
            ),
            (
                ".gradle/caches",
                Cat::PackageCaches,
                Safety::Safe,
                "Gradle Cache",
            ),
            (
                ".m2/repository",
                Cat::PackageCaches,
                Safety::Safe,
                "Maven Repository Cache",
            ),
            (
                ".rustup/toolchains",
                Cat::RustCargo,
                Safety::Review,
                "Rustup Toolchains",
            ),
            (
                ".nvm/versions",
                Cat::NodeJs,
                Safety::Review,
                "NVM Node Versions",
            ),
        ],
    );

    let direct_root = dir(
        "Caches",
        vec![dir("com.zed.Zed", vec![file("db", 120_000_000)])],
    );
    let direct_tree = pack_tree(
        PathBuf::from("/Users/dev/Library/Caches"),
        direct_root,
        ScanStats::default(),
    );
    assert_hits(
        &detect_bloat(&direct_tree),
        &[(
            "com.zed.Zed",
            Cat::PackageCaches,
            Safety::Safe,
            "macOS App Cache",
        )],
    );
}
