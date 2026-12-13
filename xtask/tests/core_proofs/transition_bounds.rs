use super::settings::{SATURATED, SETTINGS};
use xtask::core_proofs::{validate_harnesses, ProofError, HARNESSES, HARNESS_COVERS};

const COMMANDS: [&str; 2] = [
    "proofs::digits::admission_requires_every_key_in_a_full_command",
    "proofs::digits::every_key_position_obeys_the_send_deadline_and_final_pause",
];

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
        } else if COMMANDS.contains(&name) {
            33
        } else if SETTINGS.contains(&name) {
            bound(name)
        } else {
            12
        };
        let covers = (0..count)
            .map(|index| format!("kani::cover!(probe == {index});"))
            .collect::<String>();
        let path = name.strip_prefix("proofs::").ok_or(ProofError::Harnesses)?;
        let (file, function) = match path.split_once("::") {
            Some((module, function)) => (children.entry(module).or_default(), function),
            None => (&mut root, path),
        };
        file.push_str(&format!(
            "#[kani::proof]\n#[kani::unwind({unwind})]\nfn {function}() {{ let probe: u8 = kani::any(); assert!(probe.saturating_add(1) >= probe); {covers} }}\n"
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
fn each_proof_requires_one_unambiguous_loop_bound() {
    let source = include_str!("../../../crates/core/src/proofs.rs");
    for extra in [
        "#[kani::unwind(1)]",
        "#[kani::unwind(999)]",
        "#[kani::unwind(unknown)]",
    ] {
        let changed = source.replacen("#[kani::proof]", &format!("{extra}\n#[kani::proof]"), 1);
        assert!(
            matches!(
                super::validate_harnesses(&changed),
                Err(ProofError::Harnesses)
            ),
            "{extra}"
        );
    }
}

#[test]
fn full_phone_commands_require_all_positions_and_the_loop_exit() -> Result<(), ProofError> {
    for name in COMMANDS {
        checked_bound(name, 33)?;
        for rejected in [1, 32, 34, 66] {
            assert!(checked_bound(name, rejected).is_err(), "{name}: {rejected}");
        }
    }
    Ok(())
}

#[test]
fn existing_harnesses_keep_their_original_bound_range() -> Result<(), ProofError> {
    for name in HARNESSES
        .into_iter()
        .filter(|name| !SETTINGS.contains(name) && !COMMANDS.contains(name))
    {
        for bound in [1, 32] {
            checked_bound(name, bound)?;
        }
        assert!(checked_bound(name, 33).is_err(), "{name}");
        assert!(checked_bound(name, 66).is_err(), "{name}");
    }
    Ok(())
}
