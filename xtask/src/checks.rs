#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    VendoredSources,
    Sources,
    CoreMsrv,
    Node,
    Browser,
    Clippy,
    Types,
    Tests,
    FuzzClippy,
    FuzzTests,
}

/// The hosted job runs a local check completely or only its product part.
#[derive(Clone, Copy, Debug)]
pub enum HostedCheck {
    Complete(Check),
    BrowserPage,
    ProductTests,
}

impl HostedCheck {
    pub fn local(self) -> Check {
        match self {
            Self::Complete(check) => check,
            Self::BrowserPage => Check::Browser,
            Self::ProductTests => Check::Tests,
        }
    }
}

pub fn local_checks() -> &'static [Check] {
    &[
        Check::VendoredSources,
        Check::Sources,
        Check::CoreMsrv,
        Check::Node,
        Check::Browser,
        Check::Clippy,
        Check::Types,
        Check::Tests,
        Check::FuzzClippy,
        Check::FuzzTests,
    ]
}

pub fn hosted_checks() -> &'static [HostedCheck] {
    &[
        HostedCheck::Complete(Check::VendoredSources),
        HostedCheck::Complete(Check::Sources),
        HostedCheck::BrowserPage,
        HostedCheck::ProductTests,
    ]
}
