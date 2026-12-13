use super::{Check, ProofError};
use std::collections::BTreeMap;

pub(super) type Contracts = BTreeMap<String, Contract>;

#[derive(Default)]
pub(super) struct Contract {
    pub covers: Vec<Condition>,
    pub assertions: Vec<Condition>,
}

pub(super) struct Condition {
    pub line: usize,
    pub column: usize,
    pub expression: String,
}

impl Condition {
    pub fn from_macro(value: &syn::Macro) -> Self {
        let start = value.path.segments[0].ident.span().start();
        let tokens = value.tokens.to_string();
        Self {
            line: start.line,
            column: start.column + 1,
            expression: tokens.trim_end_matches(',').to_owned(),
        }
    }

    fn matches(&self, check: &Check, prefix: &str) -> bool {
        let Some(location) = &check.location else {
            return false;
        };
        if !location.position().is_ok_and(|(line, column)| {
            line.get() as usize == self.line && column.get() as usize == self.column
        }) {
            return false;
        }
        let Some(reported) = check
            .description
            .as_deref()
            .and_then(|text| text.strip_prefix(prefix))
        else {
            return false;
        };
        match (
            syn::parse_str::<syn::Expr>(&self.expression),
            syn::parse_str::<syn::Expr>(reported),
        ) {
            (Ok(source), Ok(result)) => source == result,
            _ => false,
        }
    }
}

pub(super) fn validate(
    contracts: &Contracts,
    results: &[super::HarnessResult],
) -> Result<(), ProofError> {
    for result in results {
        let expected = contracts
            .get(&result.harness_id)
            .ok_or(ProofError::Harnesses)?;
        let file = harness_file(&result.harness_id)?;
        let mut missing: Vec<_> = expected.assertions.iter().collect();
        for check in &result.checks {
            if check.category == "cover"
                && !expected
                    .covers
                    .iter()
                    .any(|goal| goal.matches(check, "cover condition: "))
            {
                let (line, column) = check
                    .location
                    .as_ref()
                    .ok_or(ProofError::Results)?
                    .position()?;
                return Err(ProofError::CoverMismatch {
                    harness: result.harness_id.clone(),
                    check: check.id,
                    line: line.get(),
                    column: column.get(),
                });
            }
            if check.reports_condition(&result.harness_id, &file) {
                let Some(index) = missing
                    .iter()
                    .position(|test| test.matches(check, "assertion failed: "))
                else {
                    let (line, column) = check
                        .location
                        .as_ref()
                        .ok_or(ProofError::Results)?
                        .position()?;
                    return Err(ProofError::AssertionMismatch {
                        harness: result.harness_id.clone(),
                        line: line.get() as usize,
                        column: column.get() as usize,
                    });
                };
                missing.swap_remove(index);
            }
        }
        if let Some(test) = missing.first() {
            return Err(ProofError::AssertionMismatch {
                harness: result.harness_id.clone(),
                line: test.line,
                column: test.column,
            });
        }
    }
    Ok(())
}

pub(super) fn harness_file(harness: &str) -> Result<String, ProofError> {
    let (module, _) = harness.rsplit_once("::").ok_or(ProofError::Results)?;
    Ok(format!("../src/{}.rs", module.replace("::", "/")))
}
