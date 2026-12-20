use super::Header;
use crate::digest::{CredentialEncoding, Credentials, DigestError};

const RESPONSE: &str = "877579be0585f470537b474714e1b081f147be3e64929fc7fd7feef79fa16404";

fn authorization(extra: &str) -> String {
    format!(
        "Digest username=\"alice\", realm=\"example.net\", nonce=\"server-nonce\", uri=\"sip:registrar.example.net\", response=\"{RESPONSE}\", algorithm=SHA-256, qop=auth-int, cnonce=\"client-nonce\", nc=00000001{extra}"
    )
}

fn refusal(source: &str) -> Option<DigestError> {
    Header::parse(source)
        .and_then(|header| header.authorization().map(drop))
        .err()
}

#[test]
fn a_digest_header_can_have_4096_octets() {
    let padded = |length| format!("{:<length$}", authorization(""));
    assert_eq!(refusal(&padded(4096)), None);
    assert_eq!(refusal(&padded(4097)), Some(DigestError::Invalid));
}

#[test]
fn a_digest_header_separates_attributes_with_tabs_and_refuses_other_controls() {
    assert_eq!(refusal(&authorization("").replace(", ", ",\t")), None);
    for source in [
        format!("\u{1}{}", authorization("")),
        authorization(", opaque=\"a\tb\""),
        authorization(", opaque=\"a\\\tb\""),
        authorization(", opaque=\"\\é\""),
    ] {
        assert_eq!(refusal(&source), Some(DigestError::Invalid), "{source:?}");
    }
}

#[test]
fn a_digest_attribute_has_a_name_of_1_to_32_octets() {
    let named = |length| authorization(&format!(", {}=value", "n".repeat(length)));
    for length in [1, 32] {
        assert_eq!(refusal(&named(length)), None, "{length}");
    }
    for length in [0, 33] {
        assert_eq!(
            refusal(&named(length)),
            Some(DigestError::Invalid),
            "{length}"
        );
    }
}

#[test]
fn a_digest_attribute_has_a_value_of_2048_octets_at_most() {
    for quote in ["", "\""] {
        let valued =
            |length| authorization(&format!(", extension={quote}{}{quote}", "v".repeat(length)));
        assert_eq!(refusal(&valued(2048)), None, "{quote}");
        assert_eq!(
            refusal(&valued(2049)),
            Some(DigestError::Invalid),
            "{quote}"
        );
    }
}

#[test]
fn a_digest_response_is_a_whole_lowercase_hash() {
    for changed in [
        RESPONSE[1..].to_owned(),
        format!("{RESPONSE}0"),
        RESPONSE.to_uppercase(),
    ] {
        let source = authorization("").replace(RESPONSE, &changed);
        assert_eq!(refusal(&source), Some(DigestError::Invalid), "{changed}");
    }
}

#[test]
fn a_hash_for_the_right_password_is_refused_under_another_realm_or_user() -> Result<(), DigestError>
{
    let credentials = Credentials::new("alice", "sample-password", "example.net")?;
    let accepted = |source: &str| {
        Header::parse(source)?.authorization()?.verify_credentials(
            "REGISTER",
            b"v=0\r\ns=call\r\n",
            &credentials,
            CredentialEncoding::Unspecified,
        )
    };
    let source = authorization("");
    assert!(accepted(&source)?);
    assert!(!accepted(
        &source.replace("realm=\"example.net\"", "realm=\"other.invalid\"")
    )?);
    assert!(!accepted(
        &source.replace("username=\"alice\"", "username=\"bob\"")
    )?);
    Ok(())
}

#[test]
fn an_extended_username_names_a_well_formed_language() {
    let named = |language: &str| {
        authorization("").replace(
            "username=\"alice\"",
            &format!("username*=UTF-8'{language}'alice"),
        )
    };
    let longest = format!("{}abc", "abcdefgh-".repeat(28));
    for language in ["", "en", "abcdefgh", "en-12345678", longest.as_str()] {
        assert_eq!(refusal(&named(language)), None, "{language}");
    }
    for language in ["abcdefghi", "en-123456789", "en--us", "en-a_b", "1en"] {
        assert_eq!(
            refusal(&named(language)),
            Some(DigestError::Invalid),
            "{language}"
        );
    }
    assert_eq!(
        refusal(&named(&format!("{longest}d"))),
        Some(DigestError::Invalid)
    );
}

#[test]
fn a_username_keeps_256_octets_after_preparation() -> Result<(), DigestError> {
    let longest = "a".repeat(256);
    assert_eq!(CredentialEncoding::Utf8.username(&longest)?, longest);
    assert_eq!(
        CredentialEncoding::Utf8.username(&"a".repeat(257)).err(),
        Some(DigestError::Invalid)
    );
    Ok(())
}
