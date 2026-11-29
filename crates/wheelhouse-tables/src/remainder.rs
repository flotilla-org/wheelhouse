//! What a subscription still takes from `flotilla pm connect`: whatever
//! flotillad's described tables don't describe yet. The tables give every
//! project, convoy and agent session, with its caption, parent and opens
//! ([`crate::Subjects`]); pm connect's own convoys, vessels and sessions,
//! and its projects' labels and opening actions, are left out, and the
//! rest of what it sends is applied as it comes:
//!
//! - standing roles, their attempts and `workspace.primary.*`;
//! - change requests, issues and forges, and what they belong to;
//! - project repository membership, checkouts and a project's counts;
//! - readiness, summaries and attention.

use wheelhouse_core::{MetadataPatch, MetadataTarget};

/// The kinds whose every entity the tables give.
const DESCRIBED: [&str; 3] = ["convoy", "vessel", "session"];

/// A project's facts the tables give.
fn described_project_fact(key: &str) -> bool {
    key == "display.label" || key.starts_with("display.label.") || key.starts_with("action.primary.")
}

/// `patch` as far as the tables don't describe it, or `None` if they
/// describe all of it.
pub fn pm_connect_remainder(mut patch: MetadataPatch) -> Option<MetadataPatch> {
    let MetadataTarget::Entity(entity) = &patch.target else { return Some(patch) };
    if DESCRIBED.contains(&entity.kind.as_str()) {
        return None;
    }
    if entity.kind == "project" {
        patch.set.retain(|key, _| !described_project_fact(key));
        patch.unset.retain(|key| !described_project_fact(key));
        if patch.set.is_empty() && patch.unset.is_empty() {
            return None;
        }
    }
    Some(patch)
}
