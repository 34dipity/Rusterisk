use super::{Check, ProofError};
use std::collections::BTreeMap;

pub(super) type Goals = BTreeMap<String, Vec<Condition>>;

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

    pub fn matches(&self, check: &Check) -> bool {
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
            .and_then(|text| text.strip_prefix("cover condition: "))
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

pub(super) fn validate(goals: &Goals, results: &[super::HarnessResult]) -> Result<(), ProofError> {
    for result in results {
        let expected = goals.get(&result.harness_id).ok_or(ProofError::Harnesses)?;
        for check in &result.checks {
            if check.category == "cover" && !expected.iter().any(|goal| goal.matches(check)) {
                return Err(ProofError::Results);
            }
        }
    }
    Ok(())
}
