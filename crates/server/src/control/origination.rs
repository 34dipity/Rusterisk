use super::{CallKey, ChannelEntry, ChannelSnapshot, Control, ControlError, Effect, Outcome};
use rusterisk_api::{calls::CallRequest, ChannelId, ChannelState};
use rusterisk_core::{Call, MediaTasks};

impl Control {
    pub(crate) fn call_origin(
        &mut self,
        request: &CallRequest,
        destination: Option<rusterisk_config::Destination>,
        timeout: u16,
        now: u64,
        timestamp: &str,
    ) -> Result<(CallKey, Outcome), ControlError> {
        self.require_call_slots(1 + usize::from(destination.is_some()))?;
        let deadline = now
            .checked_add(u64::from(timeout) * 1000)
            .ok_or(ControlError::Capacity)?;
        let generation = self.call_generation(0)?;
        let id = ChannelId::try_from(format!("origin-{generation:016x}"))?;
        let key = CallKey {
            id: id.clone(),
            generation,
        };
        let endpoint = format!("PJSIP/{}", request.from);
        let profile = self.settings.current();
        let capsule = self.native_capsule(&key, profile, &endpoint)?;
        let snapshot = ChannelSnapshot {
            id: id.clone(),
            state: ChannelState::Down,
            from: request.from.clone(),
            caller: request.from.clone(),
            number: request.number.clone(),
            creationtime: timestamp.into(),
        };
        self.channels.insert(
            id,
            ChannelEntry {
                call: Call::outgoing(generation),
                endpoint: request.from.clone(),
                snapshot,
                deadline: Some(deadline),
                dtmf: None,
                dial: None,
                after_pickup: destination,
                media_tasks: MediaTasks::new(generation),
                music: None,
                settings: self.settings.retain(profile)?,
                pending_native: Some(capsule),
            },
        )?;
        let mut outcome = Outcome::empty();
        outcome.effects.push(Effect::Start {
            key: key.clone(),
            settings: profile,
            endpoint,
            caller: request.number.clone(),
        });
        outcome.history.push(super::CallHistoryEvent::Started {
            key: key.clone(),
            timestamp: timestamp.into(),
        });
        Ok((key, outcome))
    }
}
