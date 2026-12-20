use super::{Campaign, DecisionMutationError, Inventory, Phase, Scope};
use std::collections::BTreeMap;

/// The reports of a campaign in which a test notices every change.
pub struct CompletedCampaign {
    reports: BTreeMap<String, Vec<u8>>,
    noticed: usize,
}

impl CompletedCampaign {
    /// Judges one report for each list and part of the scope.
    pub fn judge(
        scope: &Scope,
        reports: BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, DecisionMutationError> {
        let expected: Vec<_> = Phase::all(scope)
            .into_iter()
            .filter(|phase| !matches!(phase, Phase::Fetch))
            .map(Phase::label)
            .collect();
        if let Some(label) = reports.keys().find(|label| !expected.contains(label)) {
            return Err(DecisionMutationError::Results(format!(
                "{label}: the scope has no such report"
            )));
        }
        let reported = |phase: Phase| {
            let label = phase.label();
            reports.get(&label).ok_or_else(|| {
                DecisionMutationError::Results(format!("{label}: the report is missing"))
            })
        };
        let mut caught = 0;
        for group in scope.groups {
            let inventory = Inventory::read(group, reported(Phase::List(group))?)?;
            let mut campaign = Campaign::new(&inventory);
            for part in 0..group.shards {
                campaign.add(reported(Phase::Part(group, part))?)?;
            }
            let equivalent: Vec<_> = scope
                .equivalent
                .iter()
                .filter(|entry| group.files.contains(&entry.file))
                .copied()
                .collect();
            let noticed = campaign.finish(&equivalent)?;
            println!(
                "decision mutation: {}: {} changes; {noticed} noticed by a test; {} recorded as harmless",
                group.label,
                inventory.len(),
                equivalent.len()
            );
            caught += noticed;
        }
        Ok(Self {
            reports,
            noticed: caught,
        })
    }

    pub const fn noticed(&self) -> usize {
        self.noticed
    }

    pub fn reports(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.reports
            .iter()
            .map(|(label, report)| (label.as_str(), report.as_slice()))
    }
}
