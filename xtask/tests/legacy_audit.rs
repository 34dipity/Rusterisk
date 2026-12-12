use xtask::legacy_audit::{assess, AuditError};

const MANIFEST: &str = include_str!("../../tests/interop/node-ari-client/package.json");
const LOCK: &str = include_str!("../../tests/interop/node-ari-client/package-lock.json");
const FINDINGS: &str = r#"{"auditReportVersion":2,"vulnerabilities":{
"ari-client":{"name":"ari-client","severity":"moderate","via":["request"],"nodes":["node_modules/ari-client"]},
"request":{"name":"request","severity":"critical","via":["form-data"],"nodes":["node_modules/request"]},
"form-data":{"name":"form-data","severity":"critical","via":[{"name":"form-data","dependency":"form-data","url":"https://github.com/advisories/GHSA-fjxv-7rqg-78g4"},{"name":"form-data","dependency":"form-data","url":"https://github.com/advisories/GHSA-hmw2-7cc7-3qxx"}],"nodes":["node_modules/form-data"]}},
"metadata":{"vulnerabilities":{"info":0,"low":0,"moderate":1,"high":0,"critical":2,"total":3}}}"#;

fn registry_lock() -> Result<String, AuditError> {
    let mut lock: serde_json::Value = serde_json::from_str(LOCK)?;
    let packages = lock["packages"]
        .as_object_mut()
        .ok_or(AuditError::Boundary)?;
    packages.retain(|path, _| {
        !matches!(
            path.as_str(),
            "project-service-only" | "node_modules/tinyglobby"
        )
    });
    Ok(lock.to_string())
}

#[test]
fn the_node_call_fixture_has_no_runtime_client_dependencies() -> Result<(), AuditError> {
    let locked: serde_json::Value = serde_json::from_str(LOCK)?;
    let packages = locked["packages"].as_object().ok_or(AuditError::Boundary)?;
    for name in [
        "ari-client",
        "@types/ari-client",
        "swagger-client",
        "request",
    ] {
        assert!(
            !packages.contains_key(&format!("node_modules/{name}")),
            "{name}"
        );
    }
    Ok(())
}

const CLEAN: &str = r#"{"auditReportVersion":2,"vulnerabilities":{},"metadata":{"vulnerabilities":{"info":0,"low":0,"moderate":0,"high":0,"critical":0,"total":0}}}"#;

#[test]
fn the_private_node_fixture_rejects_all_advisories() -> Result<(), AuditError> {
    let lock = registry_lock()?;
    assess(MANIFEST, &lock, CLEAN)?;
    for report in [
        FINDINGS,
        "{}",
        &CLEAN.replace("\"total\":0", "\"total\":1"),
        &CLEAN.replace("\"low\":0", "\"low\":1"),
    ] {
        assert!(assess(MANIFEST, &lock, report).is_err());
    }
    assert!(matches!(
        assess(MANIFEST, &lock, &" ".repeat(1024 * 1024 + 1)),
        Err(AuditError::Capacity)
    ));
    Ok(())
}

#[test]
fn only_registry_tools_at_the_declared_versions_and_licenses_pass() -> Result<(), AuditError> {
    let registry_lock = registry_lock()?;
    let lock = registry_lock.as_str();
    assess(MANIFEST, lock, CLEAN)?;
    assert!(assess(&MANIFEST.replace("true", "false"), lock, CLEAN).is_err());
    let mut manifest: serde_json::Value = serde_json::from_str(MANIFEST)?;
    manifest["dependencies"] = serde_json::json!({"client": "1.0.0"});
    assert!(assess(&manifest.to_string(), lock, CLEAN).is_err());
    for (field, replacement) in [
        ("version", "1.0.0"),
        ("resolved", "file:replacement"),
        ("license", "GPL-3.0-only"),
        ("integrity", ""),
    ] {
        let mut changed: serde_json::Value = serde_json::from_str(lock)?;
        changed["packages"]["node_modules/eslint"][field] = replacement.into();
        assert!(
            assess(MANIFEST, &changed.to_string(), CLEAN).is_err(),
            "{field}"
        );
    }
    Ok(())
}
