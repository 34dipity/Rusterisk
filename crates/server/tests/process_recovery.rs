use rusterisk_api::{diagnosis::Registration, history::CallOutcome};
use rusterisk_client::{CallEvent, CallState, Client, MediaRequest};
use rusterisk_media::{AudioFormat, Frame, RtpSender};
use rusterisk_server::{rtp::SocketPair, ControlError};
use rusterisk_test_support::Wait;
use std::{net::SocketAddr, path::Path, time::Duration};

#[cfg(unix)]
#[path = "process_recovery/exhausted_descriptors.rs"]
mod exhausted_descriptors;
#[path = "process_recovery/load.rs"]
mod load;
#[path = "rtp/pcmu.rs"]
mod pcmu;
#[path = "process_recovery/process.rs"]
mod process;
use process::{combine, failure, ChildServer};

#[path = "sip_call/wire.rs"]
mod wire;
use wire::response;
#[path = "process_recovery/phones.rs"]
mod phones;
#[path = "process_recovery/recorded_signal.rs"]
mod recorded_signal;
#[path = "sip_call/registration.rs"]
mod registration;
use recorded_signal::verify_signal;

fn operator(address: SocketAddr) -> Result<Client, ControlError> {
    Client::new(&format!("http://{address}"), "operator", "test-password").map_err(failure)
}

async fn history(address: SocketAddr, other: CallOutcome) -> Result<(), ControlError> {
    let page = operator(address)?
        .call_history(None, None)
        .await
        .map_err(failure)?;
    assert_eq!(page.records.len(), 4);
    for outcome in [CallOutcome::Completed, other] {
        assert_eq!(
            page.records
                .iter()
                .filter(|entry| entry.outcome == outcome)
                .count(),
            2
        );
    }
    Ok(())
}

#[tokio::test]
async fn forced_process_exit_recovers_audio_and_history_through_the_next_server_start(
) -> Result<(), ControlError> {
    recovery(Path::new(env!("CARGO_BIN_EXE_rusterisk")), false).await
}

async fn hear(from: &phones::Phone, to: &phones::Phone, level: i16) -> Result<(), ControlError> {
    let mut sender = RtpSender::new(AudioFormat::Pcmu, 0, [33; 10])?;
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let mut bytes = [0; 2048];
    let heard = async {
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    let packet = sender.packet(Frame::new(&[level; 160], 8000)?)?.encode()?;
                    let audio = from.audio.data();
                    audio.send_to(&packet, from.target).await.map_err(failure)?;
                }
                received = to.audio.data().recv_from(&mut bytes) => {
                    let (size, _) = received.map_err(failure)?;
                    let packet = rusterisk_media::RtpPacket::parse(&bytes[..size])?;
                    if pcmu::matches(&packet, &[level.into(); 160], 300) {
                        return Ok(());
                    }
                }
            }
        }
    };
    Wait::Ready.bounded(heard).await.map_err(failure)?
}

#[tokio::test]
async fn registered_phones_ring_and_hear_speech_after_a_killed_server_restarts(
) -> Result<(), ControlError> {
    let root = tempfile::tempdir().map_err(failure)?;
    let data = root.path().join("data");
    phones::settings(root.path(), 4)?;
    let mut server = ChildServer::start(root.path(), &data, root.path().join("first.log")).await?;
    let target = server.phone.ok_or(ControlError::ServiceClosed)?;
    let registered = async {
        let desks = phones::desks(target, 0).await?;
        let [removed, _] = phones::desks(target, 1).await?;
        let local = removed.local_addr().map_err(failure)?;
        let password = "phone-102";
        let left = registration::register(&removed, target, local, "102", password, 2, 0).await?;
        assert_eq!(left, 0);
        Ok(desks)
    };
    let desks = server.supervise(registered).await?;
    let mut server = ChildServer::start(root.path(), &data, root.path().join("second.log")).await?;
    let target = server.phone.ok_or(ControlError::ServiceClosed)?;
    let address = server.address();
    let ringing = async {
        let client = phones::client(address)?;
        let pair = phones::ring(&client, target, 0, desks).await?;
        let [left, right] = &pair.phones;
        hear(left, right, 2000).await?;
        hear(right, left, 6000).await?;
        pair.end(&client).await?;
        for (number, expected) in [
            ("102", Registration::Absent),
            ("103", Registration::Present),
        ] {
            let route = operator(address)?.diagnose_extension("100", number).await;
            let route = route.map_err(failure)?;
            assert_eq!(route.destinations[0].registration, expected);
        }
        Ok(())
    };
    server.supervise(ringing).await
}

async fn recovery(binary: &Path, backup: bool) -> Result<(), ControlError> {
    let root = tempfile::tempdir().map_err(failure)?;
    let settings = root.path().join("config");
    let data = root.path().join("data");
    std::fs::create_dir(&settings).map_err(failure)?;
    phones::settings(&settings, 4)?;
    let mut server =
        ChildServer::start_from(binary, &settings, &data, root.path().join("first.log")).await?;
    let target = server.phone.ok_or(ControlError::ServiceClosed)?;
    let address = server.address();
    let client = phones::client(address)?;
    let mut events = client.events().await.map_err(failure)?;
    server
        .supervise(async {
            phones::dial(&client, target, 0).await?.end(&client).await?;
            let call = phones::dial(&client, target, 1).await?;
            // The second phone can receive its ACK before the server pairs the two phones.
            loop {
                let event = events.next().await.map_err(failure)?;
                if let CallEvent::Updated { call: update } =
                    event.ok_or(ControlError::ServiceClosed)?
                {
                    if update.id == call.id
                        && matches!(update.state, CallState::Answered | CallState::Connected)
                    {
                        break;
                    }
                }
            }
            let mut senders = [
                RtpSender::new(AudioFormat::Pcmu, 0, [31; 10])?,
                RtpSender::new(AudioFormat::Pcmu, 0, [32; 10])?,
            ];
            for name in ["complete", "interrupted"] {
                let id = rusterisk_api::ChannelId::try_from(name.to_owned())?;
                client
                    .call_media(&call.id, &MediaRequest::Record { name: id.clone() })
                    .await
                    .map_err(failure)?;
                let recordings = data.join("recordings");
                let mut changes =
                    rusterisk_test_support::DirectoryChanges::new(&recordings).map_err(failure)?;
                let mut tick = tokio::time::interval(Duration::from_millis(20));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                for _ in 0..30 {
                    tick.tick().await;
                    for (phone, sender) in call.phones.iter().zip(&mut senders) {
                        let packet = sender.packet(Frame::new(&[2000; 160], 8000)?)?.encode()?;
                        phone
                            .audio
                            .data()
                            .send_to(&packet, phone.target)
                            .await
                            .map_err(failure)?;
                    }
                }
                if name == "complete" {
                    client
                        .call_media(&call.id, &MediaRequest::StopRecording { name: id })
                        .await
                        .map_err(failure)?;
                    loop {
                        let event = events
                            .next()
                            .await
                            .map_err(failure)?
                            .ok_or(ControlError::ServiceClosed)?;
                        if let CallEvent::RecordingFinished { id, name, stored } = event {
                            assert_eq!(id, call.id);
                            assert_eq!(name.as_str(), "complete");
                            assert!(stored);
                            break;
                        }
                    }
                    let complete = recordings.join("complete.wav");
                    while !complete.try_exists().map_err(failure)? {
                        changes.changed().await.map_err(failure)?;
                    }
                    verify_signal(&complete)?;
                } else {
                    let partial = recordings.join("interrupted.partial");
                    while std::fs::metadata(&partial).map_err(failure)?.len() < 44 + 1280 {
                        changes.changed().await.map_err(failure)?;
                    }
                }
            }
            history(address, CallOutcome::Active).await?;
            assert_eq!(phones::current(&client).await?.len(), 1);
            Ok(())
        })
        .await?;
    assert!(!server.terminate()?.success());
    let db = rusqlite::Connection::open(data.join("calls.sqlite3")).map_err(failure)?;
    let writing:u32=db.query_row("SELECT count(*) FROM recording_operations WHERE name='interrupted' AND operation='create' AND phase='writing'",[],|row| row.get(0)).map_err(failure)?;
    assert_eq!(writing, 1);
    drop(db);
    let audio = std::fs::read(data.join("recordings/complete.wav")).map_err(failure)?;
    let saved = root.path().join("backup");
    if backup {
        std::fs::create_dir(&saved).map_err(failure)?;
        copy_tree(&settings, &saved.join("config"))?;
        copy_tree(&data, &saved.join("data"))?;
    }
    verify_install(binary, root.path(), &audio).await?;
    if backup {
        let restored = root.path().join("restored");
        copy_tree(&saved, &restored)?;
        verify_install(binary, &restored, &audio).await?;
    }
    root.close().map_err(failure)
}

fn copy_tree(source: &Path, target: &Path) -> Result<(), ControlError> {
    std::fs::create_dir(target).map_err(failure)?;
    for entry in std::fs::read_dir(source).map_err(failure)? {
        let entry = entry.map_err(failure)?;
        let destination = target.join(entry.file_name());
        let kind = entry.file_type().map_err(failure)?;
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), destination).map_err(failure)?;
        } else {
            return Err(ControlError::Invalid("Unexpected backup entry"));
        }
    }
    Ok(())
}

async fn verify_install(binary: &Path, root: &Path, audio: &[u8]) -> Result<(), ControlError> {
    let data = root.join("data");
    let mut restarted = ChildServer::start_from(
        binary,
        &root.join("config"),
        &data,
        root.join("restarted.log"),
    )
    .await?;
    let address = restarted.address();
    restarted
        .supervise(async {
            history(address, CallOutcome::Interrupted).await?;
            let client = phones::client(address)?;
            assert!(phones::current(&client).await?.is_empty());
            let id = rusterisk_client::CallId::try_from("pair-1".to_owned())?;
            assert!(matches!(
                client.originate(&id, &phones::request(1)).await,
                Err(rusterisk_client::Error::Api { status: 409, .. })
            ));
            let http = reqwest::Client::builder()
                .no_proxy()
                .timeout(Wait::Io.duration())
                .build()
                .map_err(failure)?;
            for name in ["complete", "interrupted"] {
                let file = data.join(format!("recordings/{name}.wav"));
                verify_signal(&file)?;
                let downloaded = http
                    .get(format!(
                        "http://{address}/rusterisk/recordings/{name}/archive"
                    ))
                    .basic_auth("operator", Some("test-password"))
                    .send()
                    .await
                    .map_err(failure)?
                    .error_for_status()
                    .map_err(failure)?
                    .bytes()
                    .await
                    .map_err(failure)?;
                assert_eq!(downloaded.as_ref(), std::fs::read(&file).map_err(failure)?);
                if name == "complete" {
                    assert_eq!(downloaded.as_ref(), audio);
                }
            }
            assert!(!data
                .join("recordings/interrupted.partial")
                .try_exists()
                .map_err(failure)?);
            let route = operator(address)?
                .diagnose_extension("100", "101")
                .await
                .map_err(failure)?;
            assert_eq!(
                route
                    .destinations
                    .first()
                    .and_then(|entry| entry.endpoint.as_deref()),
                Some("101")
            );
            Ok(())
        })
        .await
}

#[tokio::test]
async fn missing_process_settings_leave_the_directory_untouched() -> Result<(), ControlError> {
    let root = tempfile::tempdir().map_err(failure)?;
    let result = ChildServer::start_from(
        &root.path().join("missing"),
        root.path(),
        &root.path().join("data"),
        root.path().join("server.log"),
    )
    .await;
    assert!(matches!(result, Err(ControlError::Configuration(_))));
    assert!(std::fs::read_dir(root.path())
        .map_err(failure)?
        .next()
        .is_none());
    root.close().map_err(failure)
}

#[tokio::test]
async fn every_load_profile_uses_disjoint_phone_numbers_within_capacity() -> Result<(), ControlError>
{
    for count in [0u8, 2, 16, 64] {
        let root = tempfile::tempdir().map_err(failure)?;
        phones::settings(root.path(), count)?;
        let config = rusterisk_config::Config::load(root.path()).map_err(failure)?;
        let routes = config.phone_routes();
        let app = routes.app("recovery").ok_or(ControlError::Capacity)?;
        assert_eq!(app.originate_from.len(), usize::from(count.max(2) / 2));
        for index in 0..count / 2 {
            let dial = phones::request(index);
            assert!(app.originate_from.contains(&dial.from));
            assert!(app.destinations.contains(&dial.number));
            assert!(routes.lookup(&dial.from, &dial.number).is_some());
            assert_ne!(dial.from, dial.number);
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_failed_or_panicking_scenario_reaps_its_server() -> Result<(), ControlError> {
    for unexpected_status in [false, true] {
        let root = tempfile::tempdir().map_err(failure)?;
        phones::settings(root.path(), 2)?;
        let mut server = ChildServer::start(
            root.path(),
            &root.path().join("data"),
            root.path().join("scenario.log"),
        )
        .await?;
        let result = server
            .supervise(async {
                assert!(!unexpected_status, "unexpected registration status");
                Err::<(), _>(ControlError::Invalid("configuration read failed"))
            })
            .await;
        let reaped = server.child.try_wait().map_err(failure)?.is_some();
        server.terminate()?;
        assert!(result.is_err());
        assert!(reaped);
        root.close().map_err(failure)?;
    }
    Ok(())
}

#[tokio::test]
async fn an_unavailable_distribution_binary_cannot_start_a_process_check(
) -> Result<(), ControlError> {
    let root = tempfile::tempdir().map_err(failure)?;
    phones::settings(root.path(), 2)?;
    let missing = root.path().join("missing-server");
    assert!(ChildServer::start_from(
        &missing,
        root.path(),
        &root.path().join("data"),
        root.path().join("server.log")
    )
    .await
    .is_err());
    root.close().map_err(failure)
}

#[tokio::test]
#[ignore = "Requires the candidate server executable."]
async fn the_candidate_restores_recordings_from_a_stopped_backup() -> Result<(), ControlError> {
    let next = std::env::var_os("RUSTERISK_CANDIDATE_SERVER")
        .map(std::path::PathBuf::from)
        .ok_or(ControlError::Invalid(
            "The candidate server binary is required",
        ))?;
    recovery(&next, true).await
}

#[tokio::test]
async fn two_phone_pairs_can_end_independently_before_process_shutdown() -> Result<(), ControlError>
{
    let root = tempfile::tempdir().map_err(failure)?;
    phones::settings(root.path(), 4)?;
    let mut server = ChildServer::start(
        root.path(),
        &root.path().join("data"),
        root.path().join("server.log"),
    )
    .await?;
    let client = phones::client(server.address())?;
    let target = server.phone.ok_or(ControlError::ServiceClosed)?;
    server
        .supervise(async {
            let first = phones::dial(&client, target, 0).await?;
            let second = phones::dial(&client, target, 1).await?;
            first.end(&client).await?;
            let active = phones::current(&client).await?;
            assert_eq!(active.len(), 1);
            assert_eq!(active[0].id, second.id);
            second.end(&client).await?;
            assert!(phones::current(&client).await?.is_empty());
            Ok(())
        })
        .await
}
