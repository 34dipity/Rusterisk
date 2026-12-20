#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Settings,
    Controls,
    Sip,
    Media,
    Calls,
}

pub struct Seed {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub valid: bool,
}

pub(crate) const REGISTRATION_UDP: &[u8] = b"SIP/2.0 200 Response\r\nVia: SIP/2.0/UDP 127.0.0.1:5068;rport;branch=z9hG4bK-reg-00000000000000000000000000005678-7\r\nFrom: <sip:account@provider.example>;tag=reg-00000000000000000000000000005678\r\nTo: <sip:account@provider.example>;tag=registrar\r\nCall-ID: reg-00000000000000000000000000001234@rusterisk\r\nCSeq: 7 REGISTER\r\nContent-Length: 0\r\n\r\n";
pub(crate) const REGISTRATION_TCP: &[u8] = b"SIP/2.0 200 Response\r\nVia: SIP/2.0/TCP 127.0.0.1:5068;rport;branch=z9hG4bK-reg-00000000000000000000000000005678-7\r\nFrom: <sip:account@provider.example>;tag=reg-00000000000000000000000000005678\r\nTo: <sip:account@provider.example>;tag=registrar\r\nCall-ID: reg-00000000000000000000000000001234@rusterisk\r\nCSeq: 7 REGISTER\r\nContent-Length: 0\r\n\r\n";
pub(crate) const REGISTRATION_TLS: &[u8] = b"SIP/2.0 200 Response\r\nVia: SIP/2.0/TLS 127.0.0.1:5068;rport;branch=z9hG4bK-reg-00000000000000000000000000005678-7\r\nFrom: <sips:account@provider.example>;tag=reg-00000000000000000000000000005678\r\nTo: <sips:account@provider.example>;tag=registrar\r\nCall-ID: reg-00000000000000000000000000001234@rusterisk\r\nCSeq: 7 REGISTER\r\nContent-Length: 0\r\n\r\n";

impl Target {
    pub const ALL: [Self; 5] = [
        Self::Settings,
        Self::Controls,
        Self::Sip,
        Self::Media,
        Self::Calls,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Controls => "media_controls",
            Self::Sip => "sip",
            Self::Media => "media_packets",
            Self::Calls => "calls",
        }
    }

    pub const fn features(self) -> &'static str {
        match self {
            Self::Settings | Self::Controls => "fuzz",
            Self::Sip | Self::Calls => "fuzz,signaling",
            Self::Media => "fuzz,media",
        }
    }

    /// How long one input can run before the fuzzer reports a hang.
    /// A run of whole calls bounds its own steps, so a longer limit hides no endless run.
    /// It keeps a short pause of a busy machine from failing the target.
    pub const fn seconds_per_input(self) -> u8 {
        match self {
            Self::Settings | Self::Controls | Self::Sip | Self::Media => 2,
            Self::Calls => 20,
        }
    }

    pub fn seeds(self) -> &'static [Seed] {
        match self {
            Self::Settings => &[
                Seed { name: "extension", bytes: b"[extensions.101]\npassword='sample'\n", valid: true },
                Seed { name: "group", bytes: b"[extensions.101]\npassword='sample'\n[groups.600]\nmembers=['101']\n", valid: true },
                Seed { name: "trunk", bytes: b"[extensions.101]\npassword='sample'\n[trunks.provider]\nusername='account'\npassword='test'\ncontact='sip:line@127.0.0.1:5070'\n[[routes]]\nfrom=['101']\nnumber='901'\ntrunk='provider'\nsend='5550101'\n", valid: true },
                Seed { name: "unknown-member", bytes: b"[extensions.101]\npassword='sample'\n[groups.600]\nmembers=['102']\n", valid: false },
                Seed { name: "forwarding-loop", bytes: b"[extensions.101]\npassword='sample'\nbusy='102'\n[extensions.102]\npassword='test'\nno_answer='101'\n", valid: false },
                Seed { name: "line-capacity", bytes: &[b'x'; 4097], valid: false },
                Seed { name: "invalid-utf8", bytes: b"\xff\0", valid: false },
            ],
            Self::Controls => &[
                Seed { name: "answer", bytes: b"ANSWER", valid: true },
                Seed { name: "json-direction", bytes: br#"{"command":"SET_MEDIA_DIRECTION","direction":"both"}"#, valid: true },
                Seed { name: "correlation", bytes: b"MARK_MEDIA correlation", valid: true },
                Seed { name: "flow", bytes: b"MEDIA_XOFF", valid: true },
                Seed { name: "json-flow", bytes: br#"{"event":"MEDIA_XON","channel_id":"fuzzer"}"#, valid: true },
                Seed { name: "dtmf", bytes: b"DTMF_END digit:# channel_id:fuzzer", valid: true },
                Seed { name: "foreign-channel", bytes: br#"{"event":"MEDIA_XON","channel_id":"foreign"}"#, valid: false },
                Seed { name: "command-capacity", bytes: &[b'x'; 129], valid: false },
                Seed { name: "event-capacity", bytes: &[b'x'; 65501], valid: false },
                Seed { name: "invalid-utf8", bytes: b"\xff\0", valid: false },
            ],
            Self::Sip => &[
                Seed { name: "options", bytes: b"OPTIONS sip:fuzzer@localhost SIP/2.0\r\nContent-Length: 0\r\n\r\n", valid: true },
                Seed { name: "keepalive", bytes: b"\r\n\r\n", valid: true },
                Seed { name: "binary-body", bytes: b"OPTIONS sip:fuzzer SIP/2.0\r\nContent-Length: 2\r\n\r\n\0\xff", valid: true },
                Seed { name: "sdp", bytes: b"v=0\r\nc=IN IP4 127.0.0.1\r\nm=audio 9000 RTP/AVP 0 101\r\na=rtpmap:101 telephone-event/8000\r\na=fmtp:101 0-15\r\na=sendonly\r\n", valid: true },
                Seed { name: "duplicate-length", bytes: b"OPTIONS sip:fuzzer SIP/2.0\r\nContent-Length: 0\r\nl: 0\r\n\r\n", valid: false },
                Seed { name: "incomplete", bytes: b"OPTIONS sip:fuzzer SIP/2.0\r\nContent-Length: 9\r\n\r\nshort", valid: false },
                Seed { name: "capacity", bytes: &[b'A'; 16385], valid: false },
                Seed { name: "registration-udp-final", bytes: REGISTRATION_UDP, valid: true },
                Seed { name: "registration-tcp-final", bytes: REGISTRATION_TCP, valid: true },
                Seed { name: "registration-tls-final", bytes: REGISTRATION_TLS, valid: true },
                Seed { name: "registration-incomplete", bytes: b"SIP/2.0 200 Response\r\nVia: ", valid: false },
                Seed { name: "registration-invalid-status", bytes: b"SIP/2.0 ??? Response\r\nContent-Length: 0\r\n\r\n", valid: false },
                Seed { name: "registration-invalid-line", bytes: b"SIP/2.0 200 Response\nContent-Length: 0\n\n", valid: false },
                Seed { name: "registration-message-capacity", bytes: &[b'A'; 16385], valid: false },
            ],
            Self::Media => &[
                Seed { name: "terminate", bytes: b"\0\0\0", valid: true },
                Seed { name: "digit", bytes: b"\x03\0\x01#", valid: true },
                Seed { name: "audio", bytes: b"\x10\0\x04\x01\x02\x03\x04", valid: true },
                Seed { name: "rtp", bytes: b"\x80\0\0\x01\0\0\0\x02\0\0\0\x03\x11\x22", valid: true },
                Seed { name: "telephone-event", bytes: b"\x05\x8a\0\xa0", valid: true },
                Seed { name: "oversized-audio", bytes: b"\x10\xff\xff", valid: false },
                Seed { name: "odd-audio", bytes: b"\x10\0\x03\x01\x02\x03", valid: false },
                Seed { name: "rtp-capacity", bytes: &[0; 2049], valid: false },
            ],
            Self::Calls => &[
                Seed { name: "phone-call", bytes: b"\x80\x10\xa0\x10", valid: true },
                Seed { name: "gateway-call", bytes: b"\x81\x10\xa0\x10", valid: true },
                Seed { name: "server-call", bytes: b"\x90\x10\xc3\x10\xb1\x10", valid: true },
                Seed { name: "registered-phone", bytes: b"\xf0\x10\x91\x10\xb0\x10", valid: true },
                Seed { name: "repeated-registration", bytes: b"\xf0\x20\x58\x10\x91\x10\xb0\x10", valid: true },
                Seed { name: "lost-acknowledgment", bytes: b"\x80\x10\xa0\x00\x20\x58\x10", valid: true },
                Seed { name: "repeated-invitation", bytes: b"\x80\x30\x10\xa0\x30\x10", valid: true },
                Seed { name: "overtaken-packets", bytes: b"\x80\x81\x01\x01\x10\xa0\xa0\x01\x10", valid: true },
                Seed { name: "lost-goodbye", bytes: b"\x80\x10\xa0\x10\xd0\x20\x58\x10", valid: false },
                Seed { name: "cancelled-call", bytes: b"\x90\x10\xd0\x10", valid: false },
                Seed { name: "refused-call", bytes: b"\x81\x10\xd0\x10", valid: false },
                Seed { name: "damaged-invitation", bytes: b"\x80\x43\x10\x61\x10", valid: false },
                Seed { name: "outage", bytes: b"\x80\x10\xa0\x7f\x20\x20\x20\x10", valid: false },
                Seed { name: "step-capacity", bytes: &[0x80; 129], valid: false },
            ],
        }
    }
}
pub const MAX_INPUT: usize = 65536;
