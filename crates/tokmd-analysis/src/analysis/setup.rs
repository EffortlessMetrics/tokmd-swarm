use tokmd_analysis_types::{AnalysisSource, DerivedReport};

use crate::derived::{build_tree, derive_below_roots};

use super::{AnalysisRequest, Inventory};

pub(super) fn build_derived(inventory: &Inventory<'_>, req: &AnalysisRequest) -> DerivedReport {
    let mut derived = derive_below_roots(inventory.export, req.window_tokens, &inventory.roots);
    if req.args.format.contains("tree") {
        derived.tree = Some(build_tree(inventory.export));
    }
    derived
}

pub(super) fn source_with_signature(
    mut source: AnalysisSource,
    signature: String,
) -> AnalysisSource {
    if source.base_signature.is_none() {
        source.base_signature = Some(signature);
    }
    source
}
