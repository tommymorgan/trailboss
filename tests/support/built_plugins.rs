//! The shipped plugins as scripts/build-plugins assembles them for an install.
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// A copy, in `root/plugins`, of the shipped plugins scripts/build-plugins
/// assembles. The script runs once per test binary because it also installs
/// into the plugin source directories and builds into target/.
pub fn build_plugins(root: &Path) -> PathBuf {
    static BUILT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let built = BUILT.get_or_init(|| {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("built-plugins-{}", env!("CARGO_CRATE_NAME")));
        let _ = std::fs::remove_dir_all(&out);
        let status = Command::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/build-plugins"
        ))
        .arg("--out")
        .arg(&out)
        .stdout(Stdio::null())
        .status()
        .unwrap();
        assert!(status.success(), "scripts/build-plugins failed: {status}");
        out
    });
    let out = root.join("plugins");
    copy_tree(built, &out);
    out
}

pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}
