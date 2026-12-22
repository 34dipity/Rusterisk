use super::DecisionMutationError;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// Files whose every generated change must make one of the named tests fail.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub label: &'static str,
    pub package: &'static str,
    pub files: &'static [&'static str],
    /// An empty list runs every test of the package.
    pub tests: &'static [&'static str],
    pub shards: u16,
}

/// Files that the campaign leaves unchanged.
#[derive(Clone, Copy, Debug)]
pub struct Unselected {
    pub files: &'static [&'static str],
    pub reason: &'static str,
}

/// A change that keeps the observable behavior.
#[derive(Clone, Copy, Debug)]
pub struct Equivalent {
    pub file: &'static str,
    pub change: &'static str,
    pub reason: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Scope {
    pub groups: &'static [Group],
    pub unselected: &'static [Unselected],
    pub equivalent: &'static [Equivalent],
}

fn package(path: &str) -> Option<(&str, &str)> {
    path.strip_prefix("crates/")?.split_once('/')
}

fn test_module(path: &str) -> bool {
    path.split('/')
        .any(|part| part == "tests" || part == "tests.rs" || part.ends_with("_tests.rs"))
}

impl Scope {
    /// Requires the scope file that this tool contains, so that an older tool can't judge a newer source.
    pub fn check_tool<'a>(
        mut files: impl Iterator<Item = (&'a Path, &'a [u8])>,
    ) -> Result<(), DecisionMutationError> {
        const PATH: &str = "xtask/src/decision_mutation/scope.rs";
        let own = (Path::new(PATH), &include_bytes!("scope.rs")[..]);
        if files.any(|file| file == own) {
            Ok(())
        } else {
            Err(DecisionMutationError::Scope(format!(
                "{PATH}: the source has another scope than this tool"
            )))
        }
    }

    /// Requires one place for every source file of the selected packages.
    pub fn check<'a>(
        &self,
        files: impl Iterator<Item = &'a Path>,
    ) -> Result<(), DecisionMutationError> {
        let refuse = |path: &str, reason: &str| {
            Err(DecisionMutationError::Scope(format!("{path}: {reason}")))
        };
        // Windows reports the same files with its own separator.
        let files: Vec<_> = files
            .filter_map(Path::to_str)
            .map(|path| path.replace('\\', "/"))
            .collect();
        let files: BTreeSet<&str> = files.iter().map(String::as_str).collect();
        let mut places = BTreeMap::new();
        let selected = self.groups.iter().flat_map(|group| group.files);
        let unselected = self.unselected.iter().flat_map(|entry| entry.files);
        for path in selected.chain(unselected) {
            if places.insert(*path, ()).is_some() {
                return refuse(path, "the file has two places in the scope");
            }
            if !files.contains(path) {
                return refuse(path, "the scope names a missing file");
            }
        }
        for group in self.groups {
            let directory = group
                .files
                .first()
                .and_then(|path| package(path))
                .map_or("", |(name, _)| name);
            for test in group.tests {
                let path = format!("crates/{directory}/tests/{test}.rs");
                if !files.contains(path.as_str()) {
                    return refuse(&path, "the scope names a missing test");
                }
            }
        }
        for entry in self.equivalent {
            if !self
                .groups
                .iter()
                .any(|group| group.files.contains(&entry.file))
            {
                return refuse(entry.file, "select the file of the harmless change");
            }
        }
        let packages: BTreeSet<&str> = places
            .keys()
            .filter_map(|path| package(path))
            .map(|(name, _)| name)
            .collect();
        for path in files {
            let Some((name, rest)) = package(path) else {
                continue;
            };
            if packages.contains(name)
                && rest.starts_with("src/")
                && !test_module(rest)
                && !places.contains_key(path)
            {
                return refuse(path, "select the file or record why it stays unchanged");
            }
        }
        Ok(())
    }
}

pub const SCOPE: Scope = Scope {
    groups: &[
        Group {
            label: "settings",
            package: "rusterisk-config",
            files: &[
                "crates/config/src/digest_algorithms.rs",
                "crates/config/src/lib.rs",
                "crates/config/src/music_on_hold.rs",
                "crates/config/src/numbers.rs",
                "crates/config/src/numbers/routes.rs",
                "crates/config/src/registration.rs",
                "crates/config/src/registration_uri.rs",
                "crates/config/src/runtime_validation.rs",
                "crates/config/src/runtime_validation/signaling.rs",
            ],
            tests: &[],
            shards: 12,
        },
        Group {
            label: "addresses",
            package: "rusterisk-sip",
            files: &[
                "crates/sip/src/contact.rs",
                "crates/sip/src/contact/identity.rs",
                "crates/sip/src/contact/routes.rs",
                "crates/sip/src/destination.rs",
                "crates/sip/src/dialog_target.rs",
                "crates/sip/src/reachable_address.rs",
                "crates/sip/src/route_set.rs",
                "crates/sip/src/transport.rs",
            ],
            tests: &[
                "contact_limits",
                "destination",
                "outbound_registration",
                "reachable_address",
                "recorded_routes",
                "registered_trunk",
                "registration_bindings",
                "registration_contacts",
                "registration_security",
                "uri_security",
                "websocket_contact",
            ],
            shards: 10,
        },
        Group {
            label: "media",
            package: "rusterisk-media",
            files: &[
                "crates/media/src/audiosocket_stream.rs",
                "crates/media/src/lib.rs",
                "crates/media/src/mixing.rs",
                "crates/media/src/pcm_framing.rs",
                "crates/media/src/rtcp.rs",
                "crates/media/src/rtcp/validation.rs",
                "crates/media/src/streams.rs",
                "crates/media/src/telephone_events.rs",
            ],
            tests: &[],
            shards: 12,
        },
    ],
    unselected: &[
        Unselected {
            files: &[
                "crates/sip/src/lib.rs",
                "crates/sip/src/request_identity.rs",
                "crates/sip/src/transactions.rs",
            ],
            reason: "A survey left timer and cache changes that no test notices.",
        },
        Unselected {
            files: &[
                "crates/sip/src/incoming.rs",
                "crates/sip/src/info.rs",
                "crates/sip/src/outgoing.rs",
                "crates/sip/src/outgoing/answer_previews.rs",
                "crates/sip/src/outgoing/forked.rs",
                "crates/sip/src/outgoing/profile.rs",
                "crates/sip/src/signaling_flow.rs",
                "crates/sip/src/wake.rs",
            ],
            reason: "A survey left two changes in `related_to` unnoticed, and both keep the invitation's target and routes.",
        },
        Unselected {
            files: &[
                "crates/sip/src/inbound_authentication.rs",
                "crates/sip/src/peer_lifetime.rs",
                "crates/sip/src/registrar.rs",
                "crates/sip/src/registrar/bindings.rs",
                "crates/sip/src/registrar/security.rs",
                "crates/sip/src/registration_client.rs",
                "crates/sip/src/registration_client/authentication_state.rs",
                "crates/sip/src/registration_client/response.rs",
                "crates/sip/src/registration_client/response/alternate.rs",
                "crates/sip/src/registration_client/response/authentication.rs",
                "crates/sip/src/registration_client/response/correlation.rs",
                "crates/sip/src/registration_client/response/grant.rs",
                "crates/sip/src/registration_client/response/minimum_expiration.rs",
                "crates/sip/src/registration_client/response/request.rs",
                "crates/sip/src/registration_client/response/resolved_retry.rs",
                "crates/sip/src/registration_client/response/retry_after.rs",
                "crates/sip/src/registration_client/response/updates.rs",
                "crates/sip/src/registration_client/retirement.rs",
            ],
            reason: "New tests cover the surveyed registration changes, but no complete run confirms them.",
        },
        Unselected {
            files: &[
                "crates/sip/src/digest.rs",
                "crates/sip/src/digest/encoding.rs",
                "crates/sip/src/digest/header.rs",
                "crates/sip/src/digest/header/challenge.rs",
                "crates/sip/src/digest/header/identity.rs",
            ],
            reason: "New tests cover the surveyed digest changes, but no complete run confirms them.",
        },
        Unselected {
            files: &[
                "crates/sip/src/transfer.rs",
                "crates/sip/src/transfer/attended.rs",
                "crates/sip/src/transfer/authority.rs",
                "crates/sip/src/transfer/delivery.rs",
                "crates/sip/src/transfer/dialog.rs",
                "crates/sip/src/transfer/notify.rs",
                "crates/sip/src/transfer/owners.rs",
                "crates/sip/src/transfer/progress.rs",
                "crates/sip/src/transfer/replacement.rs",
                "crates/sip/src/transfer/replaces.rs",
                "crates/sip/src/transfer/request.rs",
                "crates/sip/src/transfer/subscribe.rs",
                "crates/sip/src/transfer/wire.rs",
            ],
            reason: "A survey left ten changes unnoticed: other fields identify the cached reply, the target parser refuses the same text, and two changes keep equal values.",
        },
        Unselected {
            files: &[
                "crates/sip/src/audio_formats.rs",
                "crates/sip/src/configuration.rs",
                "crates/sip/src/header_parameters.rs",
                "crates/sip/src/media_connection.rs",
                "crates/sip/src/media_direction.rs",
                "crates/sip/src/required_options.rs",
                "crates/sip/src/session_body.rs",
                "crates/sip/src/session_description.rs",
                "crates/sip/src/session_description/fingerprints.rs",
                "crates/sip/src/stream_framing.rs",
                "crates/sip/src/telephone.rs",
                "crates/sip/src/websocket_framing.rs",
            ],
            reason: "A survey left four changes unnoticed that other comparisons cover, and three framing changes that never finish.",
        },
    ],
    equivalent: &[
        Equivalent {
            file: "crates/media/src/lib.rs",
            change: "replace | with ^ in mulaw_encode",
            reason: SEPARATE_BITS,
        },
        Equivalent {
            file: "crates/media/src/lib.rs",
            change: "replace | with ^ in alaw_encode",
            reason: SEPARATE_BITS,
        },
        Equivalent {
            file: "crates/media/src/lib.rs",
            change: "replace | with ^ in RtpPacket::encode",
            reason: SEPARATE_BITS,
        },
        Equivalent {
            file: "crates/media/src/telephone_events.rs",
            change: "replace | with ^ in TelephoneEvent::encode",
            reason: SEPARATE_BITS,
        },
        Equivalent {
            file: "crates/media/src/mixing.rs",
            change: "replace > with >= in write_clamped",
            reason: "Equal lengths leave an empty range to clear.",
        },
        Equivalent {
            file: "crates/media/src/rtcp.rs",
            change: "replace > with == in sender_reports",
            reason: SHORT_REPORTS,
        },
        Equivalent {
            file: "crates/media/src/rtcp.rs",
            change: "replace > with >= in sender_reports",
            reason: SHORT_REPORTS,
        },
        Equivalent {
            file: "crates/media/src/rtcp.rs",
            change: "replace > with == in goodbye_reports",
            reason: SHORT_REPORTS,
        },
        Equivalent {
            file: "crates/media/src/rtcp.rs",
            change: "replace > with >= in goodbye_reports",
            reason: SHORT_REPORTS,
        },
        Equivalent {
            file: "crates/media/src/rtcp.rs",
            change: "replace + with - in goodbye_reports",
            reason: SHORT_REPORTS,
        },
        Equivalent {
            file: "crates/media/src/streams.rs",
            change: "replace || with && in Codec::decoded_samples",
            reason: "The decoder counts at least one sample and at most one full Opus packet.",
        },
    ],
};

const SEPARATE_BITS: &str = "The two operands never set the same bit.";
const SHORT_REPORTS: &str = "Four sources with the longest name stay far below the packet limit.";
