use super::{
    CallKey, ChannelEntry, ChannelKind, Control, ControlError, DialplanFrame, Effect, Outcome,
};
use rusterisk_api::{calls::CallRequest, Caller, Channel, ChannelId, ChannelState, Dialplan};
use rusterisk_core::{Call, MediaTasks};
use std::collections::BTreeMap;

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
        let snapshot = Channel {
            id: id.clone(),
            name: format!("{endpoint}-{generation:08x}"),
            state: ChannelState::Down,
            accountcode: String::new(),
            caller: Caller {
                name: String::new(),
                number: request.from.clone(),
            },
            connected: Caller::default(),
            dialplan: Dialplan {
                context: request.from.clone(),
                exten: request.number.clone(),
                priority: 1,
                app_name: String::new(),
                app_data: String::new(),
            },
            creationtime: timestamp.into(),
            language: "en".into(),
            channelvars: None,
        };
        let mut routing = DialplanFrame::dormant();
        routing.after_pickup = destination;
        self.channels.insert(
            id,
            ChannelEntry {
                kind: ChannelKind::Sip,
                call: Call::outgoing(generation),
                endpoint: request.from.clone(),
                snapshot,
                arguments: Vec::new(),
                deadline: Some(deadline),
                variables: BTreeMap::new(),
                dtmf: None,
                dialplan: Some(routing),
                media_tasks: MediaTasks::new(generation),
                music: None,
                settings: self.settings.retain(profile)?,
                route_override: None,
                pending_native: Some(capsule),
                pending_websocket: None,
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
