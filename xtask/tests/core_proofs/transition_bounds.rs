use super::settings::{SATURATED, SETTINGS};
use xtask::core_proofs::{validate_harnesses, ProofError, HARNESSES, HARNESS_COVERS};

fn bound(name: &str) -> u16 {
    if name == SATURATED {
        66
    } else if name == "proofs::settings_reference_count_boundaries_preserve_publication" {
        2
    } else {
        3
    }
}

fn checked_bound(selected: &str, selected_bound: u16) -> Result<(), ProofError> {
    let mut root = String::new();
    let mut children = std::collections::BTreeMap::<&str, String>::new();
    for &(name, count) in HARNESS_COVERS {
        let unwind = if name == selected {
            selected_bound
        } else if SETTINGS.contains(&name) {
            bound(name)
        } else {
            12
        };
        let covers = "kani::cover!(true);".repeat(count);
        let path = name.strip_prefix("proofs::").ok_or(ProofError::Harnesses)?;
        let (file, function) = match path.split_once("::") {
            Some((module, function)) => (children.entry(module).or_default(), function),
            None => (&mut root, path),
        };
        file.push_str(&format!(
            "#[kani::proof]\n#[kani::unwind({unwind})]\nfn {function}() {{ assert!(true); {covers} }}\n"
        ));
    }
    for name in children.keys() {
        root.push_str(&format!("mod {name};\n"));
    }
    validate_harnesses(&root, |name| {
        children.get(name).ok_or(ProofError::Harnesses)
    })
}

#[test]
fn settings_harnesses_require_their_exact_transition_bounds() -> Result<(), ProofError> {
    for name in SETTINGS {
        let expected = bound(name);
        checked_bound(name, expected)?;
        for rejected in [expected - 1, expected + 1] {
            assert!(checked_bound(name, rejected).is_err(), "{name}: {rejected}");
        }
    }
    Ok(())
}

#[test]
fn existing_harnesses_keep_their_original_bound_range() -> Result<(), ProofError> {
    for name in HARNESSES
        .into_iter()
        .filter(|name| !SETTINGS.contains(name))
    {
        for bound in [1, 32] {
            checked_bound(name, bound)?;
        }
        assert!(checked_bound(name, 66).is_err(), "{name}");
    }
    Ok(())
}
