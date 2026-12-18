use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct TestRepo(tempfile::TempDir);

impl TestRepo {
    pub fn non_git() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    pub fn root(&self) -> &Path {
        self.0.path()
    }
    pub fn path(&self, file: &str) -> PathBuf {
        self.root().join(file)
    }
    pub fn write(&self, file: &str, body: &str) -> &Self {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
        self
    }
    pub fn remove(&self, file: &str) {
        fs::remove_file(self.path(file)).unwrap();
    }
}
