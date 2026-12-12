use super::{complete, requires};
use xtask::core_proofs::{validate_results, ProofError};

pub(super) const SATURATED: &str =
    "proofs::settings::a_full_table_commits_only_into_the_slot_that_lost_its_last_reference";

pub(super) const SETTINGS: [&str; 5] = [
    SATURATED,
    "proofs::settings_references_preserve_their_generation_until_release",
    "proofs::settings_candidates_cannot_cross_domains_or_replace_later_candidates",
    "proofs::settings_foreign_references_leave_both_domains_unchanged",
    "proofs::settings_reference_count_boundaries_preserve_publication",
];

#[test]
fn native_proofs_select_every_settings_ownership_contract() -> Result<(), ProofError> {
    requires(&SETTINGS)
}

#[test]
fn reports_without_settings_ownership_cannot_complete_the_current_proof_scope(
) -> Result<(), ProofError> {
    let mut prior = complete();
    let results = prior["verification_results"]["results"]
        .as_array_mut()
        .ok_or(ProofError::Results)?;
    results.retain(|result| {
        !result["harness_id"]
            .as_str()
            .is_some_and(|name| SETTINGS.contains(&name))
    });
    let count = results.len();
    let summary = &mut prior["verification_results"]["summary"];
    summary["total_harnesses"] = count.into();
    summary["executed"] = count.into();
    summary["successful"] = count.into();
    assert!(
        validate_results(&serde_json::to_vec(&prior).map_err(|_| ProofError::Results)?).is_err()
    );
    Ok(())
}
