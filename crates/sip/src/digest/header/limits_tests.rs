use super::Header;
use crate::digest::DigestError;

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
