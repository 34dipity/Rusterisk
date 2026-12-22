use crate::SipError;
use rusterisk_core::DtmfDigit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfFormat {
    payload_type: u8,
    rate: u32,
    events: u16,
}

impl DtmfFormat {
    pub fn parse_all(source: &str) -> Result<Vec<Self>, SipError> {
        Ok(crate::audio_formats::AudioFormats::parse(source)?.telephone)
    }

    pub fn new(payload_type: u8, rate: u32) -> Result<Self, SipError> {
        if payload_type > 127 || !matches!(rate, 8000 | 48000) {
            return Err(SipError::Unsupported);
        }
        Ok(Self {
            payload_type,
            rate,
            events: u16::MAX,
        })
    }

    pub fn negotiate(offered: &[Self], answered: &[Self]) -> Vec<Self> {
        answered
            .iter()
            .filter_map(|&answer| offered.iter().find_map(|offer| offer.common(answer)))
            .collect()
    }

    fn common(self, other: Self) -> Option<Self> {
        let events = self.events & other.events;
        (self.payload_type == other.payload_type && self.rate == other.rate && events != 0)
            .then_some(Self { events, ..self })
    }

    pub const fn payload_type(self) -> u8 {
        self.payload_type
    }
    pub const fn rate(self) -> u32 {
        self.rate
    }
    pub const fn events(self) -> u16 {
        self.events
    }
    pub const fn supports(self, digit: DtmfDigit) -> bool {
        self.events & (1 << digit.event()) != 0
    }

    pub(crate) fn with_parameters(mut self, value: &str) -> Result<Self, SipError> {
        self.events = 0;
        for part in value.split(',') {
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            let first: u8 = first.parse().map_err(|_| SipError::InvalidPacket)?;
            let last: u8 = last.parse().map_err(|_| SipError::InvalidPacket)?;
            if first > last {
                return Err(SipError::InvalidPacket);
            }
            for event in first..=last.min(15) {
                self.events |= 1 << event;
            }
        }
        Ok(self)
    }

    fn ranges(self) -> Vec<(u8, u8)> {
        let mut ranges: Vec<(u8, u8)> = Vec::with_capacity(8);
        for event in (0..16).filter(|event| self.events & (1 << event) != 0) {
            match ranges.last_mut() {
                Some((_, last)) if *last + 1 == event => *last = event,
                Some(_) | None => ranges.push((event, event)),
            }
        }
        ranges
    }

    pub fn parameters(self) -> String {
        let ranges = self.ranges().into_iter().map(|(first, last)| {
            if first == last {
                first.to_string()
            } else {
                format!("{first}-{last}")
            }
        });
        ranges.collect::<Vec<_>>().join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::DtmfFormat;

    #[test]
    fn supported_events_form_the_longest_ranges() {
        for (events, ranges) in [
            (0, &[][..]),
            (1, &[(0, 0)]),
            (0b101, &[(0, 0), (2, 2)]),
            (0b1000_0000_0000_0110, &[(1, 2), (15, 15)]),
            (u16::MAX, &[(0, 15)]),
        ] {
            let format = DtmfFormat {
                payload_type: 101,
                rate: 8000,
                events,
            };
            assert_eq!(format.ranges(), ranges);
        }
    }
}
