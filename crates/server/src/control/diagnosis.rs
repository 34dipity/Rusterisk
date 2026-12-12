use super::{endpoint_resource, Control, ControlError};
use rusterisk_api::{
    diagnosis::{ChannelDiagnosis, Disposition, RouteDiagnosis, RouteStep},
    ChannelId,
};
use rusterisk_config::{expand_variables, Application, ExpansionError};
use std::collections::BTreeSet;

#[derive(Debug)]
struct ExpansionLimit;

fn resolve(value: &str, extension: &str) -> Result<Option<String>, ExpansionLimit> {
    match expand_variables(value, |name| {
        (name == "EXTEN").then(|| extension.to_owned()).ok_or(())
    }) {
        Ok(value) => Ok((!value.contains("${")).then_some(value)),
        Err(ExpansionError::Capacity) => Err(ExpansionLimit),
        Err(ExpansionError::Syntax(_) | ExpansionError::Resolve(())) => Ok(None),
    }
}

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
        context: String,
        extension: String,
    ) -> Result<RouteDiagnosis, ControlError> {
        let channels = self
            .channels
            .iter()
            .filter(|(_, entry)| {
                entry.snapshot.dialplan.context == context
                    && entry.snapshot.dialplan.exten == extension
            })
            .map(|(id, _)| id.clone())
            .collect();
        let settings = self.settings.get(self.settings.current())?;
        if let Some(routes) = settings
            .native_profiles
            .as_ref()
            .and_then(crate::call_profiles::NativeProfileCatalog::phone_routes)
        {
            let route = routes.lookup(&context, &extension);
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
            return Ok(RouteDiagnosis {
                context,
                extension,
                channels,
                steps: Vec::new(),
                disposition,
                application: route.and_then(|route| route.delegation).map(|app| app.name),
                destinations,
            });
        }
        let trace = RouteTrace::from_priority(&settings.routes, &context, &extension, 1);
        let destinations = trace
            .targets
            .iter()
            .map(|target| {
                let endpoint = target
                    .as_deref()
                    .and_then(|target| endpoint_resource(target).ok());
                self.endpoints.diagnose(endpoint)
            })
            .collect();
        Ok(RouteDiagnosis {
            context,
            extension,
            channels,
            steps: trace.steps,
            disposition: trace.disposition,
            application: trace.application,
            destinations,
        })
    }
}

struct RouteTrace {
    steps: Vec<RouteStep>,
    disposition: Disposition,
    application: Option<String>,
    targets: Vec<Option<String>>,
}

impl RouteTrace {
    fn from_priority(
        routes: &rusterisk_config::CompiledDialplan,
        context: &str,
        extension: &str,
        priority: u16,
    ) -> Self {
        let mut trace = Self {
            steps: Vec::new(),
            disposition: Disposition::Missing,
            application: None,
            targets: Vec::new(),
        };
        trace.disposition = trace
            .follow(routes, context, extension, priority)
            .unwrap_or(Disposition::Limit);
        trace
    }

    fn follow(
        &mut self,
        routes: &rusterisk_config::CompiledDialplan,
        context: &str,
        extension: &str,
        mut priority: u16,
    ) -> Result<Disposition, ExpansionLimit> {
        let mut site = context.to_owned();
        let mut number = extension.to_owned();
        let mut seen = BTreeSet::new();
        Ok(loop {
            let Some(index) = routes.position(&site, &number, priority) else {
                break if self.steps.is_empty() {
                    Disposition::Missing
                } else {
                    Disposition::End
                };
            };
            if !seen.insert((index, number.clone())) {
                break Disposition::Loop;
            }
            if seen.len() > 128 {
                break Disposition::Limit;
            }
            let step = &routes.program().steps[usize::from(index)];
            let operation = match step.application {
                Application::NoOp(_) => "NoOp",
                Application::Set { .. } => "Set",
                Application::Answer => "Answer",
                Application::Dial { .. } => "Dial",
                Application::Stasis { .. } => "Stasis",
                Application::Playback(_) => "Playback",
                Application::Wait(_) => "Wait",
                Application::Goto { .. } => "Goto",
                Application::Hangup => "Hangup",
            };
            self.steps.push(RouteStep {
                context: site.clone(),
                pattern: step.extension.clone(),
                priority,
                operation: operation.to_owned(),
            });
            match &step.application {
                Application::Stasis { application, .. } => {
                    self.application = resolve(application, &number)?;
                    break Disposition::Stasis;
                }
                Application::Dial { destinations, .. } => {
                    for destination in destinations {
                        self.targets.push(resolve(destination, &number)?);
                    }
                    break Disposition::Dial;
                }
                Application::Goto {
                    context,
                    extension,
                    priority: next,
                } => {
                    let Some(next_site) = resolve(context.as_deref().unwrap_or(&site), &number)?
                    else {
                        break Disposition::Dynamic;
                    };
                    let Some(next_number) =
                        resolve(extension.as_deref().unwrap_or(&number), &number)?
                    else {
                        break Disposition::Dynamic;
                    };
                    site = next_site;
                    number = next_number;
                    priority = *next;
                }
                Application::Hangup => break Disposition::Hangup,
                Application::NoOp(_)
                | Application::Set { .. }
                | Application::Answer
                | Application::Playback(_)
                | Application::Wait(_) => {
                    let Some(next) = priority.checked_add(1) else {
                        break Disposition::End;
                    };
                    priority = next;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_route_values_respect_the_dialplan_expansion_boundary() -> Result<(), ExpansionLimit> {
        let limit = "7".repeat(4096);
        assert_eq!(
            resolve("${EXTEN}", &limit)?.as_deref(),
            Some(limit.as_str())
        );
        assert!(resolve("x${EXTEN}", &limit).is_err());
        assert!(resolve("${CALLERID(num)}", "201")?.is_none());
        assert_eq!(
            resolve("PJSIP/${EXTEN}", "201")?.as_deref(),
            Some("PJSIP/201")
        );
        Ok(())
    }
}
