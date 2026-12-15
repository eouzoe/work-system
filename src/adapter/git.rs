use std::path::Path;

use crate::errors::KernelError;

/// Git 物化介面（ship 出口）：現行實作委派 ship::materialize_commit。
pub trait GitMaterializer: Send + Sync {
    fn materialize_commit(&self, repo: &Path, message: &str) -> Result<String, KernelError>;
}

pub struct LocalGit;

impl GitMaterializer for LocalGit {
    fn materialize_commit(&self, repo: &Path, message: &str) -> Result<String, KernelError> {
        crate::ship::materialize_commit(repo, message)
    }
}
