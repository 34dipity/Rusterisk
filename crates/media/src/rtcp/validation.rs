use crate::{ControlKind, MediaError, MAX_PACKET};
use rtcp_types::RtcpPacketParser;

fn failure(error: rtcp_types::RtcpParseError) -> MediaError {
    MediaError::Control(error.to_string())
}

pub(crate) fn inspect_rtcp(bytes: &[u8]) -> Result<Vec<ControlKind>, MediaError> {
    inspect(bytes, |_, _| {})
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceptionReport {
    pub reporter_ssrc: u32,
    pub reported_ssrc: u32,
    pub extended_highest_sequence: u32,
    pub cumulative_lost: i32,
}

pub fn reception_report(
    bytes: &[u8],
    transmitted: impl Fn(u32, u32) -> bool,
) -> Result<Option<ReceptionReport>, MediaError> {
    let mut latest = None;
    inspect(bytes, |reporter_ssrc, block| {
        let reported_ssrc = block.ssrc();
        let sequence = block.extended_sequence_number();
        if transmitted(reported_ssrc, sequence) {
            latest = Some(ReceptionReport {
                reporter_ssrc,
                reported_ssrc,
                extended_highest_sequence: sequence,
                cumulative_lost: ((block.cumulative_lost() << 8) as i32) >> 8,
            });
        }
    })?;
    Ok(latest)
}

fn inspect(
    bytes: &[u8],
    mut report: impl FnMut(u32, rtcp_types::ReportBlock<'_>),
) -> Result<Vec<ControlKind>, MediaError> {
    if bytes.len() > MAX_PACKET {
        return Err(MediaError::Capacity);
    }
    let _compound = rtcp_types::Compound::parse(bytes).map_err(failure)?;
    let mut remaining = bytes;
    let mut kinds = Vec::with_capacity(bytes.len() / 4);
    while !remaining.is_empty() {
        let [flags, _kind, high, low, ..] = remaining else {
            return Err(MediaError::InvalidPacket);
        };
        if flags >> 6 != 2 {
            return Err(MediaError::InvalidPacket);
        }
        let length = (usize::from(u16::from_be_bytes([*high, *low])) + 1) * 4;
        let (packet, rest) = remaining
            .split_at_checked(length)
            .ok_or(MediaError::InvalidPacket)?;
        kinds.push(inspect_packet(packet, &mut report)?);
        remaining = rest;
    }
    Ok(kinds)
}

fn unpadded_length(packet: &[u8]) -> Result<usize, MediaError> {
    let [flags, _, _, _, content @ ..] = packet else {
        return Err(MediaError::InvalidPacket);
    };
    if flags & 0x20 == 0 {
        return Ok(packet.len());
    }
    let padding = content.last().copied().map_or(0, usize::from);
    if padding == 0 || padding > content.len() {
        return Err(MediaError::InvalidPacket);
    }
    Ok(packet.len() - padding)
}

fn inspect_packet(
    packet: &[u8],
    report: &mut impl FnMut(u32, rtcp_types::ReportBlock<'_>),
) -> Result<ControlKind, MediaError> {
    let [flags, kind, _high, _low, ..] = packet else {
        return Err(MediaError::InvalidPacket);
    };
    let size = unpadded_length(packet)?;
    let body = &packet[4..size];
    let count = usize::from(flags & 0x1f);
    if *kind == 202 {
        inspect_descriptions(body, count)?;
        return Ok(ControlKind::Description);
    }
    if *kind == 203 {
        inspect_goodbye(body, count)?;
    }
    let mut scratch = [0; MAX_PACKET];
    let unpadded = if size == packet.len() {
        packet
    } else {
        if !size.is_multiple_of(4) {
            return Err(MediaError::InvalidPacket);
        }
        scratch[..size].copy_from_slice(&packet[..size]);
        scratch[0] &= !0x20;
        scratch[2..4].copy_from_slice(&((size / 4 - 1) as u16).to_be_bytes());
        &scratch[..size]
    };
    Ok(
        match rtcp_types::Packet::parse(unpadded).map_err(failure)? {
            rtcp_types::Packet::Sr(sender) => {
                for block in sender.report_blocks() {
                    report(sender.ssrc(), block);
                }
                ControlKind::Sender
            }
            rtcp_types::Packet::Rr(receiver) => {
                for block in receiver.report_blocks() {
                    report(receiver.ssrc(), block);
                }
                ControlKind::Receiver
            }
            rtcp_types::Packet::Sdes(_) => ControlKind::Description,
            rtcp_types::Packet::Bye(_) => ControlKind::Goodbye,
            rtcp_types::Packet::App(_) => ControlKind::Application,
            rtcp_types::Packet::TransportFeedback(_) => ControlKind::TransportFeedback,
            rtcp_types::Packet::PayloadFeedback(_) => ControlKind::PayloadFeedback,
            rtcp_types::Packet::Xr(_) => ControlKind::Extended,
            rtcp_types::Packet::Unknown(_) => return Err(MediaError::Unsupported),
        },
    )
}

fn inspect_goodbye(body: &[u8], count: usize) -> Result<(), MediaError> {
    let reason = body.get(count * 4..).ok_or(MediaError::InvalidPacket)?;
    let Some(length) = reason.first() else {
        return Ok(());
    };
    let end = 1 + usize::from(*length);
    if end.div_ceil(4) * 4 != reason.len()
        || reason
            .get(end..)
            .ok_or(MediaError::InvalidPacket)?
            .iter()
            .any(|byte| *byte != 0)
    {
        return Err(MediaError::InvalidPacket);
    }
    Ok(())
}

fn inspect_descriptions(mut body: &[u8], count: usize) -> Result<(), MediaError> {
    let mut scratch = [0; MAX_PACKET];
    for _ in 0..count {
        let mut end = 4;
        loop {
            let kind = *body.get(end).ok_or(MediaError::InvalidPacket)?;
            end += 1;
            if kind == 0 {
                break;
            }
            let length = usize::from(*body.get(end).ok_or(MediaError::InvalidPacket)?);
            end += 1;
            let value = body
                .get(end..end + length)
                .ok_or(MediaError::InvalidPacket)?;
            if kind == 8 {
                let prefix = usize::from(*value.first().ok_or(MediaError::InvalidPacket)?);
                if prefix + 1 > value.len() {
                    return Err(MediaError::InvalidPacket);
                }
            }
            end += length;
        }
        let aligned = end.div_ceil(4) * 4;
        if body
            .get(end..aligned)
            .ok_or(MediaError::InvalidPacket)?
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(MediaError::InvalidPacket);
        }
        let (chunk, rest) = body
            .split_at_checked(aligned)
            .ok_or(MediaError::InvalidPacket)?;
        let parsed = parse_chunk(chunk, &mut scratch)?;
        if parsed.chunks().count() != 1 {
            return Err(MediaError::InvalidPacket);
        }
        body = rest;
    }
    if !body.is_empty() {
        return Err(MediaError::InvalidPacket);
    }
    Ok(())
}

fn parse_chunk<'a>(
    chunk: &[u8],
    scratch: &'a mut [u8; MAX_PACKET],
) -> Result<rtcp_types::Sdes<'a>, MediaError> {
    let size = chunk.len().checked_add(4).ok_or(MediaError::Capacity)?;
    if size > scratch.len() {
        return Err(MediaError::Capacity);
    }
    if chunk.len() < 8 || !chunk.len().is_multiple_of(4) {
        return Err(MediaError::InvalidPacket);
    }
    scratch[..2].copy_from_slice(&[0x81, 202]);
    scratch[2..4].copy_from_slice(&((size / 4 - 1) as u16).to_be_bytes());
    scratch[4..size].copy_from_slice(chunk);
    rtcp_types::Sdes::parse(&scratch[..size]).map_err(failure)
}

#[cfg(test)]
mod tests {
    use super::{parse_chunk, unpadded_length};
    use crate::{MediaError, MAX_PACKET};

    #[test]
    fn borrowed_chunks_keep_original_source_identifiers_and_item_values() -> Result<(), MediaError>
    {
        for source in [0_u32, 7, 0x00112233, u32::MAX] {
            let mut chunk = [0; 12];
            chunk[..4].copy_from_slice(&source.to_be_bytes());
            chunk[4..].copy_from_slice(&[1, 4, b'c', b'a', b'l', b'l', 0, 0]);
            let mut scratch = [0; MAX_PACKET];
            let parsed = parse_chunk(&chunk, &mut scratch)?;
            let description = parsed.chunks().next().ok_or(MediaError::InvalidPacket)?;
            assert_eq!(description.ssrc(), source);
            let item = description
                .items()
                .next()
                .ok_or(MediaError::InvalidPacket)?;
            assert_eq!(item.type_(), 1);
            assert_eq!(item.value(), &chunk[6..10]);
        }
        Ok(())
    }

    #[test]
    fn padding_leaves_the_header_of_its_packet() {
        for (padded, last, expected) in [
            (false, 0, Some(12)),
            (false, 9, Some(12)),
            (true, 1, Some(11)),
            (true, 8, Some(4)),
            (true, 0, None),
            (true, 9, None),
        ] {
            let flags = if padded { 0xa1 } else { 0x81 };
            let packet = [flags, 201, 0, 2, 0, 0, 0, 0, 0, 0, 0, last];
            assert_eq!(unpadded_length(&packet).ok(), expected, "{padded} {last}");
        }
        assert_eq!(unpadded_length(&[0x80, 203, 0, 0]).ok(), Some(4));
        for header in [0, 1] {
            assert_eq!(unpadded_length(&[0xa0, 203, 0, header]).ok(), None);
        }
    }

    #[test]
    fn a_chunk_fills_the_fixed_scratch_in_whole_words() {
        let mut scratch = [0; MAX_PACKET];
        let largest = parse_chunk(&[0; MAX_PACKET - 4], &mut scratch).err();
        assert_ne!(largest, Some(MediaError::Capacity));
        for chunk in [&[0; 4][..], &[0; 10]] {
            let refused = parse_chunk(chunk, &mut scratch).err();
            assert_eq!(refused, Some(MediaError::InvalidPacket));
        }
    }

    #[test]
    fn oversized_chunks_leave_the_fixed_scratch_untouched() {
        let mut scratch = [0xa5; MAX_PACKET];
        assert_eq!(
            parse_chunk(&[0; MAX_PACKET], &mut scratch).err(),
            Some(MediaError::Capacity)
        );
        assert_eq!(scratch, [0xa5; MAX_PACKET]);
    }
}
