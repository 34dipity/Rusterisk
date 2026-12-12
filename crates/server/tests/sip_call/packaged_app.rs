use super::super::loopback_extensions::call_during;
use super::{account, contact, failure, Phones};
use rusterisk_client::{CallEvent, CallState, ChooseDestination, Client, Error};
use rusterisk_config::Config;
use rusterisk_server::ControlError;
use std::net::SocketAddr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppTrial {
    Offline,
    Late,
}

impl AppTrial {
    pub(crate) fn settings(self, mut file: String) -> String {
        file.push_str(
            r#"
[applications.desk]
password = "office-app-pass"
originate_from = ["101"]
destinations = ["102"]
[[routes]]
from = ["gateway"]
number = "5550102"
application = "desk"
destination = "101"
"#,
        );
        if self == Self::Late {
            file.push_str("timeout = 1\n");
        }
        file
    }

    pub(crate) async fn exercise(
        self,
        phones: Phones,
        config: &Config,
        target: SocketAddr,
        http: SocketAddr,
    ) -> Result<(), ControlError> {
        let client =
            Client::new(&format!("http://{http}"), "desk", "office-app-pass").map_err(failure)?;
        let desks = [(&phones.alice, "alice"), (&phones.bob, "bob")];
        for (phone, username) in desks {
            contact(phone, account(config, username)?, target, 300).await?;
        }
        self.incoming(&phones, config, target, &client).await?;
        for (phone, username) in desks {
            contact(phone, account(config, username)?, target, 0).await?;
        }
        Ok(())
    }

    async fn incoming(
        self,
        phones: &Phones,
        config: &Config,
        target: SocketAddr,
        client: &Client,
    ) -> Result<(), ControlError> {
        let gateway = account(config, "gateway")?;
        let mut stream = match self {
            Self::Offline => None,
            Self::Late => {
                let mut stream = client.events().await.map_err(failure)?;
                assert_eq!(
                    stream.next().await.map_err(failure)?,
                    Some(CallEvent::Snapshot { calls: Vec::new() })
                );
                Some(stream)
            }
        };
        let started = tokio::time::Instant::now();
        call_during(
            target,
            &phones.gateway,
            (&gateway.username, gateway.password.expose()),
            "5550102",
            &phones.alice,
            "alice",
            async |_| {
                if let Some(events) = stream.as_mut() {
                    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
                    let Some(CallEvent::Incoming { call }) =
                        events.next().await.map_err(failure)?
                    else {
                        return Err(ControlError::Invalid("Missing incoming call"));
                    };
                    assert_eq!(call.state, CallState::AwaitingDestination);
                    assert!(matches!(
                        client
                            .choose_destination(
                                &call.id,
                                &ChooseDestination {
                                    destination: "102".into()
                                }
                            )
                            .await,
                        Err(Error::Api { status: 409, .. })
                    ));
                } else {
                    assert!(started.elapsed() < rusterisk_test_support::Wait::Ready.duration());
                }
                let mut connected = client.events().await.map_err(failure)?;
                let Some(CallEvent::Snapshot { calls }) =
                    connected.next().await.map_err(failure)?
                else {
                    return Err(ControlError::Invalid("Missing current calls"));
                };
                assert_eq!(calls.len(), 1);
                assert_eq!(calls[0].destination.as_deref(), Some("101"));
                assert_eq!(calls[0].state, CallState::Connected);
                Ok(())
            },
        )
        .await
    }
}
