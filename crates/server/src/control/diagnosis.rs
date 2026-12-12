use super::{Control, ControlError};
use rusterisk_api::{
    diagnosis::{ChannelDiagnosis, Disposition, RouteDiagnosis},
    ChannelId,
};
impl Control {
    pub(crate) fn diagnose_channels(&self) -> Result<Vec<ChannelDiagnosis>, ControlError> {
        self.channels
            .keys()
            .map(|id| self.diagnose_channel(id))
            .collect()
    }

    pub(crate) fn diagnose_channel(
        &self,
        id: &ChannelId,
    ) -> Result<ChannelDiagnosis, ControlError> {
        let entry = self
            .channels
            .get(id)
            .ok_or(ControlError::NotFound("Channel not found"))?;
        use rusterisk_api::diagnosis::HoldSource;
        let hold_source = match (
            entry.call.media() == rusterisk_core::MediaState::Held,
            !entry.call.peer_direction().can_receive(),
        ) {
            (true, true) => Some(HoldSource::Both),
            (true, false) => Some(HoldSource::Server),
            (false, true) => Some(HoldSource::Peer),
            (false, false) => None,
        };
        Ok(ChannelDiagnosis {
            id: id.clone(),
            generation: entry.call.generation(),
            creationtime: entry.snapshot.creationtime.clone(),
            state: entry.snapshot.state,
            held: hold_source.is_some(),
            hold_source,
            endpoint: entry.endpoint.clone(),
            bridge_id: entry
                .call
                .bridge()
                .map(|token| format!("media-{token:016x}")),
        })
    }

    pub(crate) fn diagnose_extension(
        &self,
        from: String,
        number: String,
    ) -> Result<RouteDiagnosis, ControlError> {
        let channels = self
            .channels
            .iter()
            .filter(|(_, entry)| {
                entry.snapshot.dialplan.context == from && entry.snapshot.dialplan.exten == number
            })
            .map(|(id, _)| id.clone())
            .collect();
        let settings = self.settings.get(self.settings.current())?;
        let routes = settings
            .native_profiles
            .as_ref()
            .and_then(crate::call_profiles::NativeProfileCatalog::phone_routes)
            .ok_or(ControlError::Invalid("Missing phone routes"))?;
        let route = routes.lookup(&from, &number);
        let disposition = if route.is_some() {
            Disposition::Dial
        } else {
            Disposition::Missing
        };
        let mut destinations = Vec::new();
        if let Some(route) = &route {
            match &route.destination {
                rusterisk_config::Destination::Local(number) => {
                    let ring = routes
                        .ring(number)
                        .ok_or(ControlError::Invalid("Missing local number"))?;
                    destinations.extend(
                        ring.members
                            .iter()
                            .map(|member| self.endpoints.diagnose(Some(member))),
                    );
                }
                rusterisk_config::Destination::Trunk { trunk, .. } => {
                    destinations.push(self.endpoints.diagnose(Some(trunk)));
                }
            }
        }
        Ok(RouteDiagnosis {
            from,
            number,
            channels,
            disposition,
            application: route.and_then(|route| route.delegation).map(|app| app.name),
            destinations,
        })
    }
}
