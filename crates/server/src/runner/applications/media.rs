use super::Runner;
use crate::CallKey;
use rusterisk_api::calls::{CallEvent, CallSide};
use rusterisk_core::DtmfDigit;

impl Runner {
    fn media_permitted(&self, app: &str, root: &CallKey) -> bool {
        self.config
            .phone_routes()
            .and_then(|routes| routes.app(app))
            .is_some_and(|account| account.media)
            && self
                .control
                .phone_routes(root)
                .is_ok_and(|routes| routes.app(app).is_some_and(|account| account.media))
    }

    pub(in crate::runner) fn received_digit(
        &mut self,
        key: &CallKey,
        digit: DtmfDigit,
        duration_ms: u32,
    ) {
        let Some(bridge) = self.control.talking_bridge(key) else {
            return;
        };
        let recipients = self
            .apps
            .active
            .iter()
            .filter_map(|((app, id), call)| {
                if self.control.talking_bridge(&call.root) != Some(bridge)
                    || !self.media_permitted(app, &call.root)
                {
                    return None;
                }
                let side = if call.root == *key {
                    CallSide::Source
                } else {
                    CallSide::Destination
                };
                Some((
                    app.clone(),
                    CallEvent::Digit {
                        id: id.clone(),
                        side,
                        digit: digit.symbol(),
                        duration_ms,
                    },
                ))
            })
            .collect::<Vec<_>>();
        for (app, event) in recipients {
            self.apps.send(&app, event);
        }
    }
}
