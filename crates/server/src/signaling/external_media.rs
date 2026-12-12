use super::{failure, Signaling};
use crate::signaling::calls;
use crate::{
    media::{AttachmentMode, AttachmentRelease},
    rtp::{RtpSession, SocketPair},
    CallKey, ControlError,
};
use rusterisk_api::{ExternalRtpTarget, StaticRtpCodec};
use rusterisk_core::PeerMediaDirection;
use rusterisk_media::AudioFormat;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

impl Signaling {
    // Queues the attachment, whose result the media task reports as a notice.
    pub(super) fn start_external_rtp(
        &mut self,
        key: CallKey,
        target: ExternalRtpTarget,
    ) -> Result<(SocketAddr, AttachmentRelease), ControlError> {
        if !self.owed.is_empty() {
            return Err(ControlError::Capacity);
        }
        if self.records.iter(calls::ACTIVE).count()
            + self.records.iter(calls::EXTERNAL).count()
            + self.external_waits()
            >= 64
        {
            return Err(ControlError::Capacity);
        }
        let ip = match target.remote().ip() {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        };
        let route = std::net::UdpSocket::bind(SocketAddr::new(ip, 0)).map_err(failure)?;
        route.connect(target.remote()).map_err(failure)?;
        let ip = route.local_addr().map_err(failure)?.ip();
        drop(route);
        let sockets = SocketPair::bind_for_slot(
            ip,
            self.config.rtp.start,
            self.config.rtp.end,
            key.handle().slot(),
        )
        .map_err(failure)?;
        let local = sockets.local_addr().map_err(failure)?;
        let format = match target.codec() {
            StaticRtpCodec::Pcmu => AudioFormat::Pcmu,
            StaticRtpCodec::Pcma => AudioFormat::Pcma,
        };
        let serial = self.next_serial();
        let release = self
            .media
            .start_attachment(
                key,
                sockets,
                RtpSession {
                    remote: target.remote(),
                    format,
                    payload_type: target.codec().payload_type(),
                    telephone: None,
                },
                PeerMediaDirection::SendReceive,
                AttachmentMode::Answered,
                serial,
            )
            .map_err(ControlError::from)?;
        Ok((local, release))
    }
}

#[test]
fn a_closed_media_service_has_a_distinct_admission_error() {
    use rusterisk_media::MediaError;
    assert_eq!(
        ControlError::from(MediaError::ServiceClosed),
        ControlError::ServiceClosed
    );
    assert_eq!(
        ControlError::from(MediaError::Capacity),
        ControlError::Capacity
    );
}
