use super::{CallKey, ChannelKind, Control, ControlError, Effect, Outcome};
use std::{collections::BTreeMap, net::SocketAddr};

impl Control {
    pub(super) fn external_rtp_admitted(
        &mut self,
        key: CallKey,
        result: Result<SocketAddr, ControlError>,
        timestamp: &str,
    ) -> Result<Outcome, ControlError> {
        let Some(entry) = self.channels.by_key_mut(&key) else {
            let mut outcome = Outcome::empty();
            outcome.effects.push(Effect::Release { key });
            return Ok(outcome);
        };
        match entry.kind {
            ChannelKind::Sip | ChannelKind::ExternalRtpAdmitted => return Ok(Outcome::empty()),
            ChannelKind::ExternalRtpPending => {}
        }
        let local = match result {
            Ok(local) if local.port() != 0 && !local.ip().is_unspecified() => local,
            Ok(_) | Err(_) => return self.end(&key.id, timestamp, 21),
        };
        entry.kind = ChannelKind::ExternalRtpAdmitted;
        let variables: BTreeMap<String, String> = [
            ("UNICASTRTP_LOCAL_ADDRESS".into(), local.ip().to_string()),
            ("UNICASTRTP_LOCAL_PORT".into(), local.port().to_string()),
        ]
        .into_iter()
        .collect();
        entry.variables.extend(variables);
        let mut snapshot = entry.snapshot.clone();
        snapshot.channelvars = Some(entry.variables.clone());
        Outcome::json(snapshot)
    }
}
