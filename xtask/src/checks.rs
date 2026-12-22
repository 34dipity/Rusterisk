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

/// The hosted job builds the browser page without its tests and leaves out the tests of `xtask`.
pub fn hosted_checks() -> &'static [Check] {
    &[
        Check::VendoredSources,
        Check::Sources,
        Check::Browser,
        Check::Tests,
    ]
}
