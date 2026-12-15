use std::collections::BTreeMap;
use std::path::Path;

use crate::errors::KernelError;
use crate::snapshot::{ManifestEntry, ScanOutcome};

/// 工作區掃描介面（purify 注入面）：現行實作委派 snapshot::scan(_fenced)。
pub trait WorkspaceScan: Send + Sync {
    fn scan(&self, root: &Path, baseline: &BTreeMap<String, ManifestEntry>, blob_dir: &Path) -> Result<ScanOutcome, KernelError>;
    fn scan_fenced(&self, root: &Path, baseline: &BTreeMap<String, ManifestEntry>, blob_dir: &Path) -> Result<ScanOutcome, KernelError>;
}

pub struct LocalScan;

impl WorkspaceScan for LocalScan {
    fn scan(&self, root: &Path, baseline: &BTreeMap<String, ManifestEntry>, blob_dir: &Path) -> Result<ScanOutcome, KernelError> {
        crate::snapshot::scan(root, baseline, blob_dir)
    }

    fn scan_fenced(&self, root: &Path, baseline: &BTreeMap<String, ManifestEntry>, blob_dir: &Path) -> Result<ScanOutcome, KernelError> {
        crate::snapshot::scan_fenced(root, baseline, blob_dir)
    }
}
