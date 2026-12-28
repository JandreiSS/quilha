//! What the tests that use a project of their own have in common.

use std::fs;
use std::path::{Path, PathBuf};

use quilha_editor::{EditorError, Harness};
use quilha_engine::render::RenderError;

/// A project in a folder that is removed at the end.
pub struct Folder(pub PathBuf);

impl Folder {
    /// With the boat of the demo in `models`, a folder.
    pub fn new(name: &str, models: &str) -> Self {
        let name = format!("quilha-editor-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join(models)).unwrap();
        let boat = root().join("demos/model/assets/boat.glb");
        fs::copy(boat, folder.join(models).join("boat.glb")).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Nothing without a GPU, unless the tests have to have one.
pub fn harness(project: &Path, scene: Option<&str>, size: (u32, u32)) -> Option<Harness> {
    match Harness::open(project, scene, size) {
        Ok(harness) => Some(harness),
        Err(EditorError::Render(RenderError::NoAdapter { .. }))
            if std::env::var_os("QUILHA_REQUIRE_GPU").is_none() =>
        {
            eprintln!("skipped: no GPU");
            None
        }
        Err(error) => panic!("{error}"),
    }
}
