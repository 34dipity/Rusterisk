use super::{number, ConfigError, Deserialize, PhoneRoutes, Settings, Source, Spanned};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    Local(String),
    Trunk {
        dialed: String,
        trunk: String,
        send: String,
    },
}

impl Destination {
    pub fn dialed(&self) -> &str {
        match self {
            Self::Local(number) | Self::Trunk { dialed: number, .. } => number,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallRoute {
    pub destination: Destination,
    pub delegation: Option<Delegation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delegation {
    pub name: String,
    pub timeout: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPermissions {
    pub password: crate::Secret,
    pub destinations: Vec<String>,
    pub originate_from: Vec<String>,
    pub media: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct App {
    password: Spanned<String>,
    destinations: Spanned<Vec<String>>,
    #[serde(default)]
    originate_from: Vec<String>,
    #[serde(default)]
    media: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    from: Spanned<Vec<String>>,
    number: Option<Spanned<String>>,
    prefix: Option<Spanned<String>>,
    destination: Option<Spanned<String>>,
    trunk: Option<Spanned<String>>,
    send: Option<Spanned<String>>,
    application: Option<Spanned<String>>,
    timeout: Option<Spanned<u16>>,
}

impl Route {
    fn check_sources(&self, source: &Source<'_>, count: usize) -> Result<(), ConfigError> {
        if self.from.get_ref().is_empty() || count > 4096 {
            return Err(source.error(
                self.from.span().start,
                "provide 1 to 4096 source and number pairs",
            ));
        }
        Ok(())
    }

    fn delegation(
        &self,
        settings: &Settings,
        source: &Source<'_>,
        position: usize,
    ) -> Result<Option<Delegation>, ConfigError> {
        match &self.application {
            Some(name) if settings.applications.contains_key(name.get_ref()) => {
                Ok(Some(Delegation {
                    name: name.get_ref().clone(),
                    timeout: source.timeout(self.timeout.as_ref(), 5)?,
                }))
            }
            None if self.timeout.is_none() => Ok(None),
            Some(_) | None => Err(source.error(position, "app routes need a configured app")),
        }
    }
}

fn dialable(value: &str) -> bool {
    number(value.strip_prefix('+').unwrap_or(value))
}

// A gateway can send a call to a name that a SIP address carries without encoding.
fn gateway_name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrefixRoute {
    trunk: String,
    delegation: Option<Delegation>,
}

fn explain_app(
    output: &mut impl std::io::Write,
    delegation: Option<&Delegation>,
) -> std::io::Result<()> {
    let Some(app) = delegation else {
        return Ok(());
    };
    write!(
        output,
        " -> app {} (fallback if offline or after {}s)",
        app.name, app.timeout
    )
}

impl PhoneRoutes {
    pub fn explain(&self, mut output: impl std::io::Write) -> std::io::Result<()> {
        for from in &self.extensions {
            for number in self.rings.keys() {
                writeln!(output, "{from} -> {number}")?;
            }
        }
        for (from, routes) in &self.routes {
            for (number, route) in routes {
                write!(output, "{from} -> {number}")?;
                explain_app(&mut output, route.delegation.as_ref())?;
                match &route.destination {
                    Destination::Local(target) => writeln!(output, " -> {target}")?,
                    Destination::Trunk { trunk, send, .. } => {
                        writeln!(output, " -> {trunk} -> {send}")?
                    }
                }
            }
        }
        for (from, prefixes) in &self.prefixes {
            for (prefix, line) in prefixes {
                write!(output, "{from} -> {prefix}...")?;
                explain_app(&mut output, line.delegation.as_ref())?;
                writeln!(output, " -> {} -> the dialed number", line.trunk)?;
            }
        }
        for (number, ring) in &self.rings {
            write!(
                output,
                "{number} rings {} for {}s",
                ring.members.join(", "),
                ring.timeout
            )?;
            if let Some(busy) = &ring.busy {
                write!(output, ", busy -> {busy}")?;
            }
            if let Some(no_answer) = &ring.no_answer {
                write!(output, ", no answer -> {no_answer}")?;
            }
            writeln!(output)?;
        }
        Ok(())
    }

    pub fn apps(&self) -> impl Iterator<Item = (&String, &AppPermissions)> {
        self.apps.iter()
    }

    pub fn app(&self, name: &str) -> Option<&AppPermissions> {
        self.apps.get(name)
    }

    pub(super) fn add_apps(
        &mut self,
        settings: &Settings,
        source: &Source<'_>,
    ) -> Result<(), ConfigError> {
        source.limit(&settings.applications, 64, "apps")?;
        for (name, entry) in &settings.applications {
            let app = entry.get_ref();
            let password = app.password.get_ref();
            let destinations = app.destinations.get_ref();
            if !super::object_name(name)
                || !(1..=256).contains(&password.len())
                || password.chars().any(char::is_control)
            {
                return Err(source.error(app.password.span().start, "invalid app name or password"));
            }
            if app.originate_from.len() > 64
                || app
                    .originate_from
                    .iter()
                    .any(|caller| !self.extensions.contains(caller))
            {
                return Err(source.error(
                    entry.span().start,
                    "apps can only originate from local extensions",
                ));
            }
            if !(1..=256).contains(&destinations.len())
                || destinations.iter().any(|destination| {
                    !self.rings.contains_key(destination)
                        && !app.originate_from.iter().any(|caller| {
                            self.lookup(caller, destination)
                                .is_some_and(|route| route.delegation.is_none())
                        })
                })
            {
                return Err(source.error(app.destinations.span().start, "invalid app destinations"));
            }
            self.apps.insert(
                name.clone(),
                AppPermissions {
                    password: crate::Secret(password.clone()),
                    originate_from: app.originate_from.clone(),
                    destinations: destinations.clone(),
                    media: app.media,
                },
            );
        }
        Ok(())
    }

    pub fn invitations(&self, destination: &Destination) -> Option<usize> {
        match destination {
            Destination::Local(number) => self.ring(number).map(|ring| ring.members.len()),
            Destination::Trunk { .. } => Some(1),
        }
    }

    pub fn lookup(&self, source: &str, number: &str) -> Option<CallRoute> {
        if let Some(route) = self
            .routes
            .get(source)
            .and_then(|routes| routes.get(number))
        {
            return Some(route.clone());
        }
        if self.extensions.contains(source) && self.rings.contains_key(number) {
            return Some(CallRoute {
                destination: Destination::Local(number.to_owned()),
                delegation: None,
            });
        }
        let line = self.prefix_route(source, number)?;
        Some(CallRoute {
            destination: Destination::Trunk {
                dialed: number.to_owned(),
                trunk: line.trunk.clone(),
                send: number.to_owned(),
            },
            delegation: line.delegation.clone(),
        })
    }

    fn prefix_route(&self, source: &str, number: &str) -> Option<&PrefixRoute> {
        let prefixes = self.prefixes.get(source).filter(|_| dialable(number))?;
        (1..=number.len())
            .rev()
            .find_map(|end| prefixes.get(number.get(..end)?))
    }

    pub(super) fn add_routes(
        &mut self,
        settings: &Settings,
        source: &Source<'_>,
    ) -> Result<(), ConfigError> {
        let mut count = 0;
        for entry in &settings.routes {
            let rule = entry.get_ref();
            let number = match (&rule.number, &rule.prefix) {
                (Some(number), None) => number,
                (None, Some(prefix)) => {
                    count += rule.from.get_ref().len();
                    rule.check_sources(source, count)?;
                    self.add_prefix(settings, source, entry, prefix)?;
                    continue;
                }
                (Some(_), Some(_)) | (None, None) => {
                    return Err(source.error(
                        entry.span().start,
                        "choose either a number or a number prefix",
                    ))
                }
            };
            let dialed = number.get_ref();
            let only_trunks = rule
                .from
                .get_ref()
                .iter()
                .all(|from| settings.trunks.contains_key(from));
            if !(dialable(dialed) || (only_trunks && gateway_name(dialed))) {
                return Err(source.error(number.span().start, "invalid dialed number"));
            }
            let destination = match (&rule.destination, &rule.trunk, &rule.send) {
                (Some(target), None, None) if self.rings.contains_key(target.get_ref()) => {
                    Destination::Local(target.get_ref().clone())
                }
                (None, Some(line), Some(send))
                    if settings.trunks.contains_key(line.get_ref()) && dialable(send.get_ref()) =>
                {
                    Destination::Trunk {
                        dialed: dialed.clone(),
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
            let delegation = rule.delegation(settings, source, entry.span().start)?;
            count += rule.from.get_ref().len();
            rule.check_sources(source, count)?;
            for from in rule.from.get_ref() {
                let phone = self.extensions.contains(from);
                if !(phone || settings.trunks.contains_key(from))
                    || (!phone && matches!(destination, Destination::Trunk { .. }))
                {
                    return Err(source.error(rule.from.span().start, "invalid route source"));
                }
                let entry = self.routes.entry(from.clone()).or_default();
                if (phone && self.rings.contains_key(dialed)) || entry.contains_key(dialed) {
                    return Err(
                        source.error(number.span().start, "duplicate route for source and number")
                    );
                }
                entry.insert(
                    dialed.clone(),
                    CallRoute {
                        destination: destination.clone(),
                        delegation: delegation.clone(),
                    },
                );
            }
        }
        Ok(())
    }

    fn add_prefix(
        &mut self,
        settings: &Settings,
        source: &Source<'_>,
        entry: &Spanned<Route>,
        prefix: &Spanned<String>,
    ) -> Result<(), ConfigError> {
        let rule = entry.get_ref();
        if prefix.get_ref() != "+" && !dialable(prefix.get_ref()) {
            return Err(source.error(prefix.span().start, "invalid number prefix"));
        }
        let trunk = rule
            .trunk
            .as_ref()
            .map(Spanned::get_ref)
            .filter(|trunk| {
                settings.trunks.contains_key(*trunk)
                    && rule.destination.is_none()
                    && rule.send.is_none()
            })
            .ok_or_else(|| {
                source.error(
                    entry.span().start,
                    "a number prefix needs a configured trunk and no other destination",
                )
            })?;
        let line = PrefixRoute {
            trunk: trunk.clone(),
            delegation: rule.delegation(settings, source, entry.span().start)?,
        };
        for from in rule.from.get_ref() {
            if !self.extensions.contains(from) {
                return Err(source.error(
                    rule.from.span().start,
                    "only a local extension can use a number prefix",
                ));
            }
            let prefixes = self.prefixes.entry(from.clone()).or_default();
            if prefixes
                .insert(prefix.get_ref().clone(), line.clone())
                .is_some()
            {
                return Err(source.error(prefix.span().start, "duplicate number prefix for source"));
            }
        }
        Ok(())
    }
}
