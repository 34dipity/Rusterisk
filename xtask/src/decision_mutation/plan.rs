use super::{DecisionMutationError, Group, Scope};
use crate::reference::ImageIdentity;
use std::time::Duration;

const TOOLCHAIN: &str = "+1.100.0";
const PART_SECONDS: u64 = 900;

#[derive(Clone, Copy, Debug)]
pub enum Phase {
    Fetch,
    List(&'static Group),
    Part(&'static Group, u16),
}

impl Phase {
    /// Lists every group's changes before the first change runs.
    pub fn all(scope: &Scope) -> Vec<Self> {
        let groups = scope.groups;
        let parts = groups
            .iter()
            .flat_map(|group| (0..group.shards).map(move |part| Self::Part(group, part)));
        std::iter::once(Self::Fetch)
            .chain(groups.iter().map(Self::List))
            .chain(parts)
            .collect()
    }

    pub fn label(self) -> String {
        match self {
            Self::Fetch => "fetch".into(),
            Self::List(group) => format!("{}-list", group.label),
            Self::Part(group, part) => {
                format!("{}-{}-of-{}", group.label, part + 1, group.shards)
            }
        }
    }
}

pub struct Step {
    pub arguments: Vec<String>,
    pub budget: Duration,
}

pub struct Plan {
    identity: String,
    source: String,
    state: String,
    image: ImageIdentity,
}

impl Plan {
    pub fn new(
        identity: &str,
        source: &str,
        state: &str,
        image: &str,
    ) -> Result<Self, DecisionMutationError> {
        let image = ImageIdentity::parse(image).ok_or(DecisionMutationError::Plan)?;
        if identity.is_empty()
            || identity.len() > 64
            || identity.starts_with('-')
            || !identity
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || [source, state].iter().any(|path| {
                path.is_empty() || path.len() > 4096 || path.contains([',', '\r', '\n', '\0'])
            })
        {
            return Err(DecisionMutationError::Plan);
        }
        Ok(Self {
            identity: identity.into(),
            source: source.into(),
            state: state.into(),
            image,
        })
    }

    fn name(&self, phase: Phase) -> String {
        format!(
            "rusterisk-decision-mutation-{}-{}",
            self.identity,
            phase.label()
        )
    }

    pub fn step(&self, phase: Phase) -> Step {
        let (network, offline) = match phase {
            Phase::Fetch => ("--network=bridge", "--env=CARGO_NET_OFFLINE=false"),
            Phase::List(_) | Phase::Part(..) => ("--network=none", "--env=CARGO_NET_OFFLINE=true"),
        };
        let mut arguments: Vec<String> = [
            "run",
            "--rm",
            "--pull=never",
            "--name",
            &self.name(phase),
            "--cpus=2",
            "--memory=2g",
            "--memory-swap=2g",
            "--pids-limit=256",
            network,
            "--read-only",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--ulimit",
            "fsize=536870912:536870912",
            "--tmpfs",
            "/tmp:mode=1777,size=128m",
            "--mount",
            &format!("type=bind,source={},target=/project,readonly", self.source),
            "--mount",
            &format!("type=bind,source={},target=/state", self.state),
            "--mount",
            // The empty volume takes the open access rights of this directory in the image.
            "type=volume,target=/var/tmp",
            "--workdir=/project",
            "--env=CARGO_HOME=/state/cargo",
            "--env=CARGO_TARGET_DIR=/var/tmp/target",
            "--env=CARGO_INCREMENTAL=0",
            "--env=CARGO_PROFILE_DEV_DEBUG=false",
            "--env=TMPDIR=/var/tmp",
            offline,
            "--entrypoint=/usr/bin/timeout",
            self.image.as_str(),
            "--signal=TERM",
            "--kill-after=10s",
            &format!("{}s", PART_SECONDS - 20),
            "cargo",
            TOOLCHAIN,
        ]
        .map(str::to_owned)
        .into();
        match phase {
            Phase::Fetch => arguments.extend(["fetch", "--locked"].map(str::to_owned)),
            Phase::List(group) => {
                arguments.extend(changes(group));
                arguments.extend(["--list", "--json"].map(str::to_owned));
            }
            Phase::Part(group, part) => {
                arguments.extend(changes(group));
                arguments.extend(
                    [
                        &format!("--shard={part}/{}", group.shards),
                        "--jobs=1",
                        "--baseline=run",
                        "--timeout=60",
                        "--build-timeout=600",
                        "--no-shuffle",
                        &format!("--output=/state/{}", phase.label()),
                    ]
                    .map(str::to_owned),
                );
                if !group.tests.is_empty() {
                    arguments.extend(["--", "--lib"].map(str::to_owned));
                    for test in group.tests {
                        arguments.extend(["--test", test].map(str::to_owned));
                    }
                }
            }
        }
        Step {
            arguments,
            budget: Duration::from_secs(PART_SECONDS),
        }
    }

    pub fn cleanup(&self, phase: Phase) -> Step {
        Step {
            arguments: ["rm", "--force", "--volumes", &self.name(phase)]
                .map(str::to_owned)
                .into(),
            budget: Duration::from_secs(30),
        }
    }
}

fn changes(group: &Group) -> Vec<String> {
    let mut arguments: Vec<String> = ["mutants", "--no-config", "--package", group.package]
        .map(str::to_owned)
        .into();
    for file in group.files {
        arguments.extend(["--file", file].map(str::to_owned));
    }
    arguments
}
