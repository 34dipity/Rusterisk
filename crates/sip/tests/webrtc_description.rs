use rusterisk_config::Codec;
use rusterisk_sip::{Session, SessionSecurity, SipError, WebRtcDescription};

#[path = "support/webrtc.rs"]
mod descriptions;
use descriptions::offer;

#[test]
fn browser_descriptions_preserve_ice_security_and_cannot_generate_plaintext_answers(
) -> Result<(), SipError> {
    let source = offer();
    let session = Session::parse(&source, &[Codec::Pcmu, Codec::Opus])?;
    assert_eq!(session.codec, Codec::Pcmu);
    assert_eq!(session.remote, "0.0.0.0:9".parse()?);
    assert!(
        matches!(&session.security, SessionSecurity::WebRtc(description) if description.as_str() == source)
    );
    assert!(!format!("{session:?}").contains("PrivateIcePassword"));
    assert!(format!("{session:?}").contains("WebRtcDescription([redacted])"));
    assert!(matches!(
        session.answer("127.0.0.1:10000".parse()?, 7),
        Err(SipError::Unsupported)
    ));
    Ok(())
}

#[test]
fn a_browser_description_accepts_each_limit_and_refuses_the_next_value() {
    let line = |length: usize| format!("a={}\r\n", "x".repeat(length - 2));
    let filled = |length: usize| {
        let seven = offer() + &line(2048).repeat(7);
        let last = line(length - seven.len() - 2);
        seven + &last
    };
    let lines = |count: usize| offer() + &line(3).repeat(count - offer().lines().count());
    let candidates = |count: usize| offer() + &"a=candidate:1\r\n".repeat(count);
    let named = |attribute: &str, length: usize| {
        let mut source: String = offer()
            .lines()
            .filter(|line| !line.starts_with(attribute))
            .map(|line| format!("{line}\r\n"))
            .collect();
        source.push_str(&format!("{attribute}{}\r\n", "x".repeat(length)));
        source
    };
    for (accepted, refused) in [
        (filled(16_384), filled(16_385)),
        (lines(256), lines(257)),
        (offer() + &line(2048), offer() + &line(2049)),
        (candidates(32), candidates(33)),
        (named("a=ice-ufrag:", 4), named("a=ice-ufrag:", 3)),
        (named("a=ice-ufrag:", 256), named("a=ice-ufrag:", 257)),
        (named("a=ice-pwd:", 22), named("a=ice-pwd:", 21)),
        (named("a=ice-pwd:", 256), named("a=ice-pwd:", 257)),
        (named("a=tls-id:", 20), named("a=tls-id:", 19)),
        (named("a=tls-id:", 255), named("a=tls-id:", 256)),
        (named("a=mid:", 16), named("a=mid:", 17)),
    ] {
        let parsed = WebRtcDescription::parse(&accepted);
        assert_eq!(
            parsed.map(|call| call.as_str() == accepted).ok(),
            Some(true)
        );
        assert!(WebRtcDescription::parse(&refused).is_err(), "{refused}");
    }
}

#[test]
fn a_description_can_list_one_effective_direction_after_its_media_lines() -> Result<(), SipError> {
    let media = offer().replace("a=sendrecv\r\n", "a=recvonly\r\n");
    let session = offer()
        .replace("a=sendrecv\r\n", "")
        .replace("t=0 0\r\n", "t=0 0\r\na=recvonly\r\n");
    let expected: Vec<String> = media.lines().map(String::from).collect();
    for source in [media, session] {
        let description = WebRtcDescription::parse(&source)?;
        let lines: Vec<&str> = description.lines_with_media_direction()?.collect();
        assert_eq!(lines, expected);
    }
    Ok(())
}

#[test]
fn missing_or_malformed_media_security_is_rejected_at_the_description_boundary() {
    for (valid, invalid) in [
        ("a=ice-ufrag:peer", "a=ice-ufrag:p"),
        ("a=ice-pwd:PrivateIcePasswordForPeer22", "a=ice-pwd:short"),
        ("a=fingerprint:sha-256 ", "a=fingerprint:sha-1 "),
        ("a=mid:0", "a=mid:0\r\na=fingerprint: 00"),
        ("a=mid:0", "a=mid:0\r\na=fingerprint:sha_9 00"),
        ("a=mid:0", "a=mid:0\r\na=fingerprint:other 0"),
        ("a=mid:0", "a=mid:0\r\na=fingerprint:other zz"),
        ("a=rtcp-mux\r\n", "a=rtcp-mux-invalid\r\n"),
        ("a=setup:actpass", "a=setup:holdconn"),
        ("a=mid:0", "a=mid:"),
        ("a=mid:0", "a=mid:-"),
        ("m=audio 9 UDP/", "m=video 9 UDP/"),
        (" UDP/TLS/RTP/SAVPF ", " RTP/SAVPF "),
        ("a=sendrecv\r\n", "m=audio 9 UDP/TLS/RTP/SAVPF 0\r\n"),
    ] {
        assert!(
            WebRtcDescription::parse(&offer().replace(valid, invalid)).is_err(),
            "{valid}"
        );
    }
    for required in [
        "a=ice-ufrag:",
        "a=ice-pwd:",
        "a=fingerprint:",
        "a=rtcp-mux",
        "a=setup:",
        "a=mid:",
    ] {
        let source = offer()
            .lines()
            .filter(|line| !line.starts_with(required))
            .collect::<Vec<_>>()
            .join("\r\n");
        assert!(WebRtcDescription::parse(&source).is_err(), "{required}");
    }
    assert!(matches!(
        WebRtcDescription::parse(&"x".repeat(16385)),
        Err(SipError::Capacity)
    ));
}

#[test]
fn tls_identifiers_preserve_legacy_peers_and_reject_invalid_media_attributes(
) -> Result<(), SipError> {
    assert_eq!(WebRtcDescription::parse(&offer())?.tls_id(), None);
    let identifier = "PrivateDtlsIdentifier0123456789";
    let source = format!("{}a=tls-id:{identifier}\r\n", offer());
    assert_eq!(
        WebRtcDescription::parse(&source)?.tls_id(),
        Some(identifier)
    );
    for invalid in [
        format!("{}a=tls-id:short\r\n", offer()),
        format!("{}a=tls-id:{}\r\n", offer(), "a".repeat(256)),
        format!("{}a=tls-id:invalid+identifier=01234\r\n", offer()),
        format!("{source}a=tls-id:{identifier}\r\n"),
        offer().replacen("m=audio", &format!("a=tls-id:{identifier}\r\nm=audio"), 1),
    ] {
        assert!(WebRtcDescription::parse(&invalid).is_err());
    }
    Ok(())
}

#[test]
fn fingerprint_sets_accept_case_insensitive_hashes_and_prefer_the_media_scope(
) -> Result<(), SipError> {
    let sha1 = ["00"; 20].join(":");
    let source = offer().replace(
        "a=fingerprint:sha-256 ",
        &format!("a=fingerprint:sha-1 {sha1}\r\na=fingerprint:SHA-256 "),
    );
    assert_eq!(WebRtcDescription::parse(&source)?.as_str(), source);
    let scoped = source.replacen(
        "m=audio",
        &format!("a=fingerprint:sha-1 {sha1}\r\nm=audio"),
        1,
    );
    WebRtcDescription::parse(&scoped)?;
    let unsupported = offer()
        .lines()
        .map(|line| {
            if line.starts_with("a=fingerprint:") {
                format!("a=fingerprint:sha-1 {sha1}")
            } else {
                line.into()
            }
        })
        .collect::<Vec<_>>()
        .join("\r\n");
    assert!(matches!(
        WebRtcDescription::parse(&unsupported),
        Err(SipError::Unsupported)
    ));
    let alternative = format!(
        "{}a=fingerprint:sha-256 {}\r\n",
        offer(),
        ["01"; 32].join(":")
    );
    assert!(matches!(
        WebRtcDescription::parse(&alternative),
        Err(SipError::Unsupported)
    ));
    Ok(())
}
