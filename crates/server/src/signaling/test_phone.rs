use super::failure;
use crate::ControlError;
use rusterisk_config::{Codec, Config, Protocol};

pub(super) fn configuration(
    protocol: Protocol,
    contact: Option<&str>,
) -> Result<Config, ControlError> {
    let mut config = Config::from_toml(
        "sip = '127.0.0.1:0'
        [management]
        username = 'operator'
        password = 'test'
        read_only = false
        [extensions.101]
        username = 'phone'
        password = 'password'
        [extensions.102]
        password = 'second'
        [applications.app]
        media = true
        password = 'test'
        originate_from = ['101']
        destinations = ['102']
        [[routes]]
        from = ['101']
        number = '100'
        application = 'app'
        destination = '102'",
    )
    .map_err(failure)?;
    config.transports[0].protocol = protocol;
    config.aors[0].contact = contact.map(String::from);
    config.endpoints[0].codecs = Vec::from([Codec::Pcmu]);
    config.rtp.start = 0;
    config.rtp.end = 0;
    Ok(config)
}

pub(super) fn credentials() -> Result<crate::Credentials, ControlError> {
    crate::Credentials::new("app".into(), "test".into())
}

pub(super) async fn originate(
    controller: &crate::Controller,
    id: &str,
) -> Result<rusterisk_api::calls::CallId, ControlError> {
    use rusterisk_api::calls::{CallId, CallRequest};
    let id = CallId::try_from(id.to_owned())?;
    let request = CallRequest {
        from: "101".into(),
        number: "102".into(),
    };
    controller
        .request_call(
            credentials()?,
            id.clone(),
            crate::runner::CallCommand::Originate(request),
        )
        .await?;
    Ok(id)
}

pub(super) fn outbound(
    config: &mut Config,
    username: &str,
    password: &str,
    realm: &str,
) -> Result<(), ControlError> {
    let mut remote = Config::from_toml(&format!(
        "[extensions.103]\nusername = '{username}'\npassword = '{password}'"
    ))
    .map_err(failure)?
    .auth
    .remove(0);
    remote.realm = realm.into();
    config.endpoints[0].outbound_auth.push(remote.name.clone());
    config.auth.push(remote);
    Ok(())
}

pub(super) async fn probe(
    controller: &crate::Controller,
) -> Result<crate::runner::ProbeLease, ControlError> {
    controller
        .start_probe(
            crate::Credentials::new("operator".into(), "test".into())?,
            None,
            "101".into(),
            30,
        )
        .await
}

pub(super) async fn answered(probe: &mut crate::runner::ProbeLease) -> Result<(), ControlError> {
    rusterisk_test_support::Wait::Ready
        .bounded(
            probe
                .progress
                .wait_for(|state| *state == crate::runner::ProbeState::Answered),
        )
        .await
        .map_err(failure)?
        .map(drop)
        .map_err(failure)
}

pub(super) async fn idle(controller: &crate::Controller) -> Result<(), ControlError> {
    rusterisk_test_support::Wait::Ready
        .bounded(controller.wait_until_idle())
        .await
        .map_err(failure)?
}

pub(super) fn tls(
    certificate: &std::path::Path,
    private_key: &std::path::Path,
    ca: &std::path::Path,
) -> Result<Config, ControlError> {
    let mut config = configuration(Protocol::Tls, None)?;
    config.transports[0].tls = Some(rusterisk_config::TlsFiles {
        certificate: certificate.to_string_lossy().into(),
        private_key: private_key.to_string_lossy().into(),
    });
    config.transports[0].ca_list_file = Some(ca.to_string_lossy().into());
    Ok(config)
}

pub(super) fn incoming(name: &str) -> Result<crate::IncomingCall, ControlError> {
    Ok(crate::IncomingCall {
        id: rusterisk_api::ChannelId::try_from(name.to_owned())?,
        endpoint: "101".into(),
        caller: "displayed-caller".into(),
        context: "101".into(),
        extension: "100".into(),
        target: crate::IncomingTarget::Dialplan,
    })
}
