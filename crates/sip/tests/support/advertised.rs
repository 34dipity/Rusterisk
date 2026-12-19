use std::net::IpAddr;

/// An address that a message from Rusterisk asks its peer to use.
pub struct Advertised {
    pub field: &'static str,
    pub ip: IpAddr,
    pub port: Option<u16>,
}

/// Reads the addresses that Rusterisk wrote, without the production parser or its address type.
/// A field that only repeats what the peer sent, such as Via in a response, is left out.
/// Returns `None` for a field that holds no readable address.
pub fn read(message: &str) -> Option<Vec<Advertised>> {
    let (head, body) = message.split_once("\r\n\r\n")?;
    let response = head.starts_with("SIP/2.0 ");
    let registrar = response
        && head
            .lines()
            .any(|line| line.starts_with("CSeq: ") && line.ends_with(" REGISTER"));
    let mut found = Vec::new();
    for line in head.lines().skip(1) {
        let (name, value) = line.split_once(": ")?;
        if name == "Contact" && !registrar {
            found.push(address("Contact", uri(value)?)?);
        } else if name == "Via" && !response {
            found.push(address("Via", value.split([' ', ';']).nth(1)?)?);
        } else if name == "From" && head.starts_with("INVITE ") {
            found.push(address("From", uri(value)?)?);
        }
    }
    let mut connection = None;
    for line in body.lines() {
        if let Some(origin) = line.strip_prefix("o=") {
            found.push(address("o=", origin.split(' ').nth(5)?)?);
        } else if let Some(value) = line.strip_prefix("c=") {
            connection = Some(address("c=", value.split(' ').nth(2)?)?);
        } else if let Some(audio) = line.strip_prefix("m=audio ") {
            found.push(Advertised {
                port: audio.split(' ').next()?.parse().ok(),
                ..connection.take()?
            });
        }
    }
    Some(found)
}

fn uri(value: &str) -> Option<&str> {
    value.split_once('@')?.1.split(['>', ';']).next()
}

fn address(field: &'static str, source: &str) -> Option<Advertised> {
    let (host, port) = match source.strip_prefix('[') {
        Some(source) => source.split_once(']')?,
        // One colon separates an IPv4 address from its port, and more belong to a bare IPv6 address.
        None if source.matches(':').count() == 1 => source.split_at(source.find(':')?),
        None => (source, ""),
    };
    Some(Advertised {
        field,
        ip: host.parse().ok()?,
        port: match port.strip_prefix(':') {
            Some(port) => Some(port.parse().ok()?),
            None => None,
        },
    })
}
