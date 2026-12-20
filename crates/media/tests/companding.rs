use rusterisk_media::{alaw_decode, alaw_encode, mulaw_decode, mulaw_encode};

fn decodes_to_the_middle_of_its_samples(convert: impl Fn(i16) -> i16, largest: i16) {
    let mut first = i32::from(-largest);
    for sample in -largest..=largest {
        let value = convert(sample);
        let next = (sample < largest).then(|| convert(sample + 1));
        if next == Some(value) {
            continue;
        }
        assert!(next.is_none_or(|next| next > value), "{sample}");
        let twice = first + i32::from(sample);
        assert!(
            (twice - 2 * i32::from(value)).abs() <= 1,
            "{first} to {sample} became {value}"
        );
        first = i32::from(sample) + 1;
    }
}

#[test]
fn mu_law_decodes_to_the_middle_of_the_samples_that_share_a_code() {
    let convert = |sample| mulaw_decode(mulaw_encode(sample));
    decodes_to_the_middle_of_its_samples(convert, 32635);
    for loudest in [32636, i16::MAX] {
        assert_eq!(convert(loudest), 32124);
        assert_eq!(convert(-loudest), -32124);
    }
    assert_eq!(convert(i16::MIN), -32124);
}

#[test]
fn a_law_decodes_to_the_middle_of_the_samples_that_share_a_code() {
    let convert = |sample| alaw_decode(alaw_encode(sample));
    decodes_to_the_middle_of_its_samples(convert, i16::MAX);
    assert_eq!(convert(i16::MIN), -32256);
}
