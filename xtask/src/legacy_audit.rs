use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

mod project_service;

#[derive(Debug)]
pub enum AuditError {
    Json(serde_json::Error),
    Io(std::io::Error),
    Capacity,
    Boundary,
    UnreviewedLicense(String),
    InvalidReport,
}

impl From<serde_json::Error> for AuditError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}
impl From<std::io::Error> for AuditError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl std::fmt::Display for AuditError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(error) => write!(formatter, "invalid dependency audit data: {error}"),
            Self::Io(error) => write!(formatter, "dependency fixture input failed: {error}"),
            Self::Capacity => formatter.write_str("dependency audit capacity exceeded"),
            Self::Boundary => formatter.write_str("dependency fixture boundary changed"),
            Self::UnreviewedLicense(name) => {
                write!(formatter, "unreviewed fixture dependency license: {name}")
            }
            Self::InvalidReport => {
                formatter.write_str("the dependency audit must report zero findings")
            }
        }
    }
}
impl std::error::Error for AuditError {}

#[derive(Deserialize)]
struct Manifest {
    private: bool,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
    #[serde(rename = "devDependencies")]
    dev_dependencies: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Lock {
    #[serde(rename = "lockfileVersion")]
    version: u8,
    packages: BTreeMap<String, LockedPackage>,
}
#[derive(Deserialize)]
struct LockedPackage {
    name: Option<String>,
    version: Option<String>,
    resolved: Option<String>,
    integrity: Option<String>,
    license: Option<String>,
    #[serde(default)]
    dev: bool,
    #[serde(default)]
    link: bool,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

fn licenses(lock: &Lock, local: Option<&project_service::Verified>) -> Result<(), AuditError> {
    for (path, package) in &lock.packages {
        if local.is_some_and(|profile| profile.contains(path)) {
            continue;
        }
        if !path.is_empty()
            && (package.link
                || package
                    .resolved
                    .as_ref()
                    .is_none_or(|url| !url.starts_with("https://registry.npmjs.org/"))
                || package.integrity.as_ref().is_none_or(|integrity| {
                    !integrity.starts_with("sha512-")
                        || integrity.len() <= 7
                        || integrity.len() > 128
                }))
        {
            return Err(AuditError::Boundary);
        }
        let known = matches!(
            package.license.as_deref(),
            Some(
                "MIT"
                    | "Apache-2.0"
                    | "BSD-2-Clause"
                    | "BSD-3-Clause"
                    | "ISC"
                    | "BlueOak-1.0.0"
                    | "MIT OR Apache-2.0"
                    | "(MIT OR Apache-2.0)"
            )
        );
        if !known
            || (!path.is_empty()
                && !package.dev
                && !local.is_some_and(|profile| profile.allows_runtime(path, package)))
        {
            return Err(AuditError::UnreviewedLicense(path.clone()));
        }
    }
    Ok(())
}

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Counts {
    info: usize,
    low: usize,
    moderate: usize,
    high: usize,
    critical: usize,
    total: usize,
}
#[derive(Deserialize)]
struct Audit {
    #[serde(rename = "auditReportVersion")]
    version: u8,
    vulnerabilities: BTreeMap<String, serde_json::Value>,
    metadata: Metadata,
}
#[derive(Deserialize)]
struct Metadata {
    vulnerabilities: Counts,
}
fn tools_are_pinned(manifest: &Manifest, lock: &Lock) -> bool {
    !manifest.dev_dependencies.is_empty()
        && manifest.dev_dependencies.iter().all(|(name, version)| {
            semver::Version::parse(version).is_ok()
                && lock
                    .packages
                    .get(&format!("node_modules/{name}"))
                    .is_some_and(|package| {
                        package.dev && package.version.as_deref() == Some(version.as_str())
                    })
        })
}

fn inputs(manifest: &str, lock: &str, report: &str) -> Result<Lock, AuditError> {
    if [manifest, lock, report]
        .iter()
        .any(|source| source.len() > 1024 * 1024)
    {
        return Err(AuditError::Capacity);
    }
    let manifest: Manifest = serde_json::from_str(manifest)?;
    let lock: Lock = serde_json::from_str(lock)?;
    if !manifest.private
        || !manifest.dependencies.is_empty()
        || lock.version != 3
        || lock.packages.len() > 512
        || !tools_are_pinned(&manifest, &lock)
    {
        return Err(AuditError::Boundary);
    }
    Ok(lock)
}

fn assess_lock(
    lock: &Lock,
    report: &str,
    local: Option<&project_service::Verified>,
) -> Result<(), AuditError> {
    licenses(lock, local)?;
    let audit: Audit = serde_json::from_str(report)?;
    if audit.version != 2
        || !audit.vulnerabilities.is_empty()
        || audit.metadata.vulnerabilities != Counts::default()
    {
        return Err(AuditError::InvalidReport);
    }
    Ok(())
}

pub fn assess(manifest: &str, lock: &str, report: &str) -> Result<(), AuditError> {
    let lock = inputs(manifest, lock, report)?;
    assess_lock(&lock, report, None)
}

pub fn assess_fixture(fixture: &Path, report: &str) -> Result<(), AuditError> {
    let manifest = project_service::read_regular(&fixture.join("package.json"))?;
    let lock_text = project_service::read_regular(&fixture.join("package-lock.json"))?;
    let lock = inputs(&manifest, &lock_text, report)?;
    let local = project_service::verify(
        fixture,
        &manifest,
        &lock,
        project_service::FixtureRole::Comparison,
    )?;
    assess_lock(&lock, report, Some(&local))
}

pub fn check_browser_fixture(fixture: &Path) -> Result<(), AuditError> {
    let manifest = project_service::read_regular(&fixture.join("package.json"))?;
    let lock = project_service::read_regular(&fixture.join("package-lock.json"))?;
    let lock: Lock = serde_json::from_str(&lock)?;
    if lock.version != 3 || lock.packages.len() > 512 {
        return Err(AuditError::Boundary);
    }
    let local = project_service::verify(
        fixture,
        &manifest,
        &lock,
        project_service::FixtureRole::Browser,
    )?;
    let manifest: Manifest = serde_json::from_str(&manifest)?;
    if !manifest.private
        || manifest.dependencies.len() != 1
        || manifest.dependencies.get("sip.js").map(String::as_str) != Some("0.21.2")
        || lock
            .packages
            .get("node_modules/sip.js")
            .is_none_or(|package| package.version.as_deref() != Some("0.21.2"))
        || !tools_are_pinned(&manifest, &lock)
    {
        return Err(AuditError::Boundary);
    }
    licenses(&lock, Some(&local))
}
