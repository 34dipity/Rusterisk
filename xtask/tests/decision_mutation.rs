use std::path::{Path, PathBuf};
use xtask::decision_mutation::{
    Campaign, CompletedCampaign, DecisionMutationError, Equivalent, Group, Inventory, Phase, Plan,
    Scope, Unselected, SCOPE,
};

const ADDRESSES: Group = Group {
    label: "addresses",
    package: "rusterisk-sip",
    files: &["crates/sip/src/contact.rs"],
    tests: &["contact_limits"],
    shards: 2,
};
const SMALL: Scope = Scope {
    groups: &[ADDRESSES],
    unselected: &[Unselected {
        files: &["crates/sip/src/wake.rs"],
        reason: "The call tests observe the wake time.",
    }],
    equivalent: &[],
};
const CHANGES: [&str; 3] = [
    "crates/sip/src/contact.rs:10:1: replace < with <= in entries",
    "crates/sip/src/contact.rs:11:1: replace > with >= in entries",
    "crates/sip/src/contact.rs:12:1: delete ! in parts",
];

fn refused<T>(result: Result<T, DecisionMutationError>, reason: &str) {
    let text = result.err().map(|error| error.to_string());
    assert!(
        text.as_ref().is_some_and(|text| text.contains(reason)),
        "expected {reason:?}, received {text:?}"
    );
}

fn mutant(name: &str) -> serde_json::Value {
    let file = name.split(':').next().unwrap_or_default();
    serde_json::json!({
        "name": name, "file": file, "replacement": "", "package": "rusterisk-sip",
        "function": {"function_name": "entries", "return_type": "", "span": null}
    })
}

fn inventory() -> Result<Inventory, DecisionMutationError> {
    let listed: Vec<_> = CHANGES.into_iter().map(mutant).collect();
    Inventory::read(&ADDRESSES, serde_json::json!(listed).to_string().as_bytes())
}

fn phase(name: &str, status: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"phase": name, "process_status": status})
}

fn passed(name: &str) -> serde_json::Value {
    phase(name, serde_json::json!("Success"))
}

fn failed(name: &str) -> serde_json::Value {
    phase(name, serde_json::json!({"Failure": 101}))
}

fn unchanged(summary: &str, phases: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({"scenario": "Baseline", "summary": summary, "phase_results": phases})
}

fn baseline() -> serde_json::Value {
    unchanged("Success", &[passed("Build"), passed("Test")])
}

fn reported(name: &str, summary: &str, phases: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({
        "scenario": {"Mutant": mutant(name)}, "summary": summary, "phase_results": phases
    })
}

fn outcome(name: &str, summary: &str) -> serde_json::Value {
    let test = match summary {
        "MissedMutant" => passed("Test"),
        "Timeout" => phase("Test", serde_json::json!("Timeout")),
        _ => failed("Test"),
    };
    reported(name, summary, &[passed("Build"), test])
}

fn shard(outcomes: &[serde_json::Value]) -> serde_json::Value {
    serde_json::json!({
        "cargo_mutants_version": "27.1.0", "end_time": "2026-12-20T00:00:00Z",
        "outcomes": outcomes
    })
}

fn campaign(
    shards: &[serde_json::Value],
    equivalent: &[Equivalent],
) -> Result<usize, DecisionMutationError> {
    let inventory = inventory()?;
    let mut campaign = Campaign::new(&inventory);
    for shard in shards {
        campaign.add(shard.to_string().as_bytes())?;
    }
    campaign.finish(equivalent)
}

fn sources(root: &Path, directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(root.join(directory))? {
        let entry = entry?;
        let path = directory.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            sources(root, &path, found)?;
        } else {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn every_source_of_a_changed_package_is_selected_or_has_a_reason() -> std::io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let mut found = Vec::new();
    for package in ["config", "media", "sip"] {
        for directory in ["src", "tests"] {
            let directory = Path::new("crates").join(package).join(directory);
            sources(root, &directory, &mut found)?;
        }
    }
    let checked = SCOPE.check(found.iter().map(PathBuf::as_path));
    assert_eq!(checked.map_err(|error| error.to_string()), Ok(()));
    Ok(())
}

#[test]
fn every_unselected_file_names_its_survey_result() {
    let unselected = SCOPE.unselected.iter();
    let unsurveyed: Vec<_> = unselected
        .filter(|entry| entry.reason.starts_with("No survey") || !entry.reason.contains("survey"))
        .flat_map(|entry| entry.files)
        .collect();
    assert_eq!(unsurveyed, Vec::<&&str>::new());
}

#[test]
fn the_campaign_changes_every_media_source() -> std::io::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("workspace missing"))?;
    let mut found = Vec::new();
    sources(root, Path::new("crates/media/src"), &mut found)?;
    let selected = SCOPE.groups.iter().flat_map(|group| group.files);
    let selected: Vec<_> = selected.map(PathBuf::from).collect();
    found.retain(|path| !selected.contains(path));
    assert_eq!(found, Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn a_source_file_outside_the_scope_is_refused() {
    let known = [
        "crates/sip/src/contact.rs",
        "crates/sip/src/wake.rs",
        "crates/sip/src/contact/response_tests.rs",
        "crates/sip/tests/contact_limits.rs",
        "crates/media/src/lib.rs",
    ];
    let check = |files: &[&str]| SMALL.check(files.iter().map(Path::new));
    assert!(check(&known).is_ok());
    let added = [&known[..], &["crates/sip/src/contact/parking.rs"]].concat();
    refused(check(&added), "crates/sip/src/contact/parking.rs");
    refused(check(&known[1..]), "crates/sip/src/contact.rs");
    refused(check(&[known[0], known[3]]), "crates/sip/src/wake.rs");
    refused(check(&known[..3]), "contact_limits");
}

#[test]
fn a_windows_path_names_the_same_source_file() {
    let windows = [
        r"crates\sip\src\contact.rs",
        r"crates\sip\src\wake.rs",
        r"crates\sip\tests\contact_limits.rs",
    ];
    let check = |files: &[&str]| SMALL.check(files.iter().map(Path::new));
    assert!(check(&windows).is_ok());
    let added = [&windows[..], &[r"crates\sip\src\contact\parking.rs"]].concat();
    refused(check(&added), "crates/sip/src/contact/parking.rs");
}

#[test]
fn a_source_file_has_one_place_in_the_scope() {
    const TWICE: Scope = Scope {
        groups: &[ADDRESSES, ADDRESSES],
        unselected: &[],
        equivalent: &[],
    };
    let files = [
        "crates/sip/src/contact.rs",
        "crates/sip/tests/contact_limits.rs",
    ];
    refused(
        TWICE.check(files.iter().map(Path::new)),
        "crates/sip/src/contact.rs",
    );
}

#[test]
fn a_harmless_change_stays_inside_the_selected_files() {
    const UNSELECTED: Scope = Scope {
        equivalent: &[Equivalent {
            file: "crates/sip/src/wake.rs",
            change: "replace at with None",
            reason: "No campaign changes the file.",
        }],
        ..SMALL
    };
    let files = [
        "crates/sip/src/contact.rs",
        "crates/sip/src/wake.rs",
        "crates/sip/tests/contact_limits.rs",
    ];
    let result = UNSELECTED.check(files.iter().map(Path::new));
    let refusal = result.err().map(|error| error.to_string());
    assert_eq!(
        refusal.map(|text| text.contains("wake.rs: select the file of the harmless change")),
        Some(true)
    );
}

#[test]
fn a_change_list_stays_inside_the_selected_files() {
    let read = |listed: &[&str]| {
        let listed: Vec<_> = listed.iter().copied().map(mutant).collect();
        Inventory::read(&ADDRESSES, serde_json::json!(listed).to_string().as_bytes())
    };
    assert!(read(&CHANGES).is_ok());
    refused(read(&[]), "no changes");
    let other = "crates/sip/src/wake.rs:1:1: replace at with None";
    refused(read(&[other]), other);
    refused(read(&[CHANGES[0], CHANGES[0]]), CHANGES[0]);
    refused(Inventory::read(&ADDRESSES, b""), "no changes");
}

#[test]
fn every_listed_change_needs_a_failing_test() -> Result<(), DecisionMutationError> {
    let caught = |index: usize| outcome(CHANGES[index], "CaughtMutant");
    let complete = [
        shard(&[baseline(), caught(0), caught(1)]),
        shard(&[
            baseline(),
            reported(CHANGES[2], "Unviable", &[failed("Build")]),
        ]),
    ];
    assert_eq!(campaign(&complete, &[])?, 2);
    for summary in ["MissedMutant", "Timeout", "Success", "Failure"] {
        let last = shard(&[baseline(), outcome(CHANGES[2], summary)]);
        refused(campaign(&[complete[0].clone(), last], &[]), CHANGES[2]);
    }
    refused(campaign(&complete[..1], &[]), CHANGES[2]);
    let again = shard(&[baseline(), caught(0), caught(2)]);
    refused(campaign(&[complete[0].clone(), again], &[]), CHANGES[0]);
    let unlisted = "crates/sip/src/contact.rs:99:1: delete ! in parts";
    let unlisted_shard = shard(&[baseline(), outcome(unlisted, "CaughtMutant")]);
    refused(campaign(&[unlisted_shard], &[]), unlisted);
    Ok(())
}

#[test]
fn a_campaign_is_complete_with_exactly_the_reports_of_its_scope(
) -> Result<(), DecisionMutationError> {
    let caught = |index: usize| outcome(CHANGES[index], "CaughtMutant");
    let listed: Vec<_> = CHANGES.into_iter().map(mutant).collect();
    let complete = std::collections::BTreeMap::from(
        [
            ("addresses-list", serde_json::json!(listed)),
            (
                "addresses-1-of-2",
                shard(&[baseline(), caught(0), caught(1)]),
            ),
            ("addresses-2-of-2", shard(&[baseline(), caught(2)])),
        ]
        .map(|(label, report)| (label.to_owned(), report.to_string().into_bytes())),
    );
    let campaign = CompletedCampaign::judge(&SMALL, complete.clone())?;
    assert_eq!(campaign.noticed(), 3);
    assert_eq!(campaign.reports().count(), 3);
    for label in complete.keys() {
        let mut reports = complete.clone();
        reports.remove(label);
        refused(CompletedCampaign::judge(&SMALL, reports), label);
    }
    let mut reports = complete;
    reports.insert("addresses-3-of-3".to_owned(), Vec::new());
    refused(
        CompletedCampaign::judge(&SMALL, reports),
        "addresses-3-of-3",
    );
    Ok(())
}

#[test]
fn every_part_first_passes_the_unchanged_tests() {
    let caught = outcome(CHANGES[0], "CaughtMutant");
    let failing = unchanged("Failure", &[passed("Build"), failed("Test")]);
    for outcomes in [
        &[caught.clone()][..],
        &[failing, caught.clone()],
        &[caught.clone(), baseline()],
        &[baseline(), baseline(), caught],
    ] {
        refused(campaign(&[shard(outcomes)], &[]), "unchanged tests");
    }
}

#[test]
fn an_interrupted_or_unknown_report_is_refused() {
    let complete = shard(&[baseline(), outcome(CHANGES[0], "CaughtMutant")]);
    for (field, value) in [
        ("end_time", serde_json::Value::Null),
        ("end_time", serde_json::json!("")),
        ("cargo_mutants_version", serde_json::json!("28.0.0")),
    ] {
        let mut report = complete.clone();
        report[field] = value;
        refused(campaign(&[report], &[]), "report");
    }
    let mut campaign_report = complete.to_string();
    campaign_report.truncate(campaign_report.len() / 2);
    let result =
        inventory().and_then(|inventory| Campaign::new(&inventory).add(campaign_report.as_bytes()));
    assert!(result.is_err());
}

#[test]
fn a_caught_claim_needs_a_build_and_a_failing_test() {
    for phases in [
        &[passed("Build")][..],
        &[passed("Build"), passed("Test")],
        &[failed("Build")],
        &[],
    ] {
        let claimed = reported(CHANGES[0], "CaughtMutant", phases);
        refused(campaign(&[shard(&[baseline(), claimed])], &[]), CHANGES[0]);
    }
}

#[test]
fn a_stopped_test_process_names_its_signal() {
    let killed = phase("Test", serde_json::json!({"Signalled": 9}));
    let stopped = reported(CHANGES[0], "CaughtMutant", &[passed("Build"), killed]);
    refused(campaign(&[shard(&[baseline(), stopped])], &[]), "signal 9");
}

#[test]
fn every_container_user_can_write_to_the_build_volume() -> Result<(), DecisionMutationError> {
    let image = format!("sha256:{}", "0".repeat(64));
    let plan = Plan::new("probe", "/source", "/state", &image)?;
    for phase in Phase::all(&SMALL) {
        let arguments = plan.step(phase).arguments;
        let given = |prefix: &str| arguments.iter().find_map(|part| part.strip_prefix(prefix));
        assert_eq!(given("type=volume,"), Some("target=/var/tmp"));
        assert_eq!(given("--env=TMPDIR="), Some("/var/tmp"));
        assert_eq!(given("--env=CARGO_TARGET_DIR="), Some("/var/tmp/target"));
    }
    Ok(())
}

#[test]
fn a_harmless_change_needs_one_current_reason() -> Result<(), DecisionMutationError> {
    const HARMLESS: Equivalent = Equivalent {
        file: "crates/sip/src/contact.rs",
        change: "delete ! in parts",
        reason: "The caller refuses the same value first.",
    };
    let caught = |index: usize| outcome(CHANGES[index], "CaughtMutant");
    let missed = [shard(&[
        baseline(),
        caught(0),
        caught(1),
        outcome(CHANGES[2], "MissedMutant"),
    ])];
    let all = [shard(&[baseline(), caught(0), caught(1), caught(2)])];
    assert_eq!(campaign(&missed, &[HARMLESS])?, 2);
    refused(campaign(&missed, &[]), CHANGES[2]);
    refused(campaign(&all, &[HARMLESS]), HARMLESS.change);
    refused(campaign(&missed, &[HARMLESS, HARMLESS]), HARMLESS.change);
    Ok(())
}
