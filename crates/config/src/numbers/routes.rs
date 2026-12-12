use super::{number, ConfigError, Deserialize, PhoneRoutes, Settings, Source, Spanned};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Local(String),
    Trunk { trunk: String, send: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallRoute {
    pub destination: Destination,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    from: Spanned<Vec<String>>,
    number: Spanned<String>,
    destination: Option<Spanned<String>>,
    trunk: Option<Spanned<String>>,
    send: Option<Spanned<String>>,
}

fn dialable(value: &str) -> bool {
    number(value.strip_prefix('+').unwrap_or(value))
}

impl PhoneRoutes {
    pub fn lookup(&self, source: &str, number: &str) -> Option<CallRoute> {
        if let Some(route) = self
            .routes
            .get(source)
            .and_then(|routes| routes.get(number))
        {
            return Some(route.clone());
        }
        (self.extensions.contains(source) && self.rings.contains_key(number)).then(|| CallRoute {
            destination: Destination::Local(number.to_owned()),
        })
    }

    pub(super) fn add_routes(
        &mut self,
        settings: &Settings,
        source: &Source<'_>,
    ) -> Result<(), ConfigError> {
        let mut count = 0;
        for entry in &settings.routes {
            let rule = entry.get_ref();
            let dialed = rule.number.get_ref();
            if !dialable(dialed) {
                return Err(source.error(rule.number.span().start, "invalid dialed number"));
            }
            let destination = match (&rule.destination, &rule.trunk, &rule.send) {
                (Some(target), None, None) if self.rings.contains_key(target.get_ref()) => {
                    Destination::Local(target.get_ref().clone())
                }
                (None, Some(line), Some(send))
                    if settings.trunks.contains_key(line.get_ref()) && dialable(send.get_ref()) =>
                {
                    Destination::Trunk {
                        trunk: line.get_ref().clone(),
                        send: send.get_ref().clone(),
                    }
                }
                _ => {
                    return Err(source.error(
                        entry.span().start,
                        "choose a local destination or a configured trunk and number",
                    ))
                }
            };
            let sources = rule.from.get_ref();
            count += sources.len();
            if sources.is_empty() || count > 4096 {
                return Err(source.error(
                    rule.from.span().start,
                    "provide 1 to 4096 source and number pairs",
                ));
            }
            for from in sources {
                let phone = self.extensions.contains(from);
                if !(phone || settings.trunks.contains_key(from))
                    || (!phone && matches!(destination, Destination::Trunk { .. }))
                {
                    return Err(source.error(rule.from.span().start, "invalid route source"));
                }
                let entry = self.routes.entry(from.clone()).or_default();
                if (phone && self.rings.contains_key(dialed)) || entry.contains_key(dialed) {
                    return Err(source.error(
                        rule.number.span().start,
                        "duplicate route for source and number",
                    ));
                }
                entry.insert(
                    dialed.clone(),
                    CallRoute {
                        destination: destination.clone(),
                    },
                );
            }
        }
        Ok(())
    }
}
