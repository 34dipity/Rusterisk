use rusterisk_config::{DigestAlgorithms, InvalidDigestAlgorithms};

#[test]
fn inbound_digest_algorithms_keep_the_reference_default_and_configured_preference(
) -> Result<(), InvalidDigestAlgorithms> {
    for (source, expected) in [
        (None, ["MD5"].as_slice()),
        (Some("SHA-256"), ["SHA-256"].as_slice()),
        (
            Some("sha-512-256, md5, SHA-256"),
            ["SHA-512-256", "MD5", "SHA-256"].as_slice(),
        ),
    ] {
        let preference: DigestAlgorithms = source.map(str::parse).transpose()?.unwrap_or_default();
        let algorithms: Vec<_> = preference
            .iter()
            .map(|algorithm| algorithm.name())
            .collect();
        assert_eq!(algorithms, expected);
    }
    Ok(())
}

#[test]
fn empty_unknown_duplicate_and_excessive_algorithm_lists_are_invalid() {
    for source in [
        "",
        "SHA-384",
        "SHA-256,",
        ",MD5",
        "MD5,,SHA-256",
        "MD5,md5",
        "SHA-256,SHA-256",
        "MD5,SHA-256,SHA-512-256,MD5",
        "MD5,SHA-256,MD5",
        "MD5,SHA-256,SHA-256",
        "MD5-sess",
        "SHA-256 SHA-512-256",
    ] {
        assert_eq!(
            source.parse::<DigestAlgorithms>(),
            Err(InvalidDigestAlgorithms),
            "{source}"
        );
    }
}

#[test]
fn an_invalid_list_explains_the_accepted_form() {
    assert_eq!(
        InvalidDigestAlgorithms.to_string(),
        "expected one to three distinct supported digest algorithms"
    );
}
