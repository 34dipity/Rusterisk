use super::{connect, desk, local_pair, media_office, starts, Runner};
use crate::{
    media::PlaybackControl, CallKey, ControlError, Effect, MediaOwner, Outcome, PlaybackCompletion,
    Signal,
};
use rusterisk_api::{
    calls::{CallEvent, CallId, CallSide, MediaRequest},
    MediaUri, SoundId,
};
use rusterisk_core::{AudioGate, MediaTaskToken, Wake};
use tokio::sync::mpsc::Receiver;

struct Pair {
    runner: Runner,
    events: Receiver<CallEvent>,
    id: CallId,
    source: CallKey,
    destination: CallKey,
}

fn connected() -> Result<Pair, ControlError> {
    let mut runner = media_office()?;
    let events = connect(&mut runner)?;
    let (id, source, destination) = local_pair(&mut runner)?;
    assert!(starts(&mut runner).is_empty());
    Ok(Pair {
        runner,
        events,
        id,
        source,
        destination,
    })
}

fn sound(name: &str) -> Result<SoundId, ControlError> {
    SoundId::try_from(name.to_owned()).map_err(|_| ControlError::Invalid("Invalid sound"))
}

impl Pair {
    fn request(&mut self, request: MediaRequest) -> Result<Outcome, ControlError> {
        self.runner.app_media(&desk()?, self.id.clone(), request, 3)
    }

    fn hold(&mut self, side: CallSide) -> Result<Outcome, ControlError> {
        let sound = Some(sound("hold")?);
        self.request(MediaRequest::Hold { side, sound })
    }

    fn resume(&mut self, side: CallSide) -> Result<Outcome, ControlError> {
        self.request(MediaRequest::Resume { side })
    }

    fn finish(
        &mut self,
        phone: &CallKey,
        token: MediaTaskToken,
        completion: PlaybackCompletion,
    ) -> Result<Vec<Effect>, ControlError> {
        self.runner.apply_signal(
            Signal::MediaPlaybackFinished {
                owner: MediaOwner::Channel(phone.clone()),
                token,
                completion,
            },
            4,
        )?;
        Ok(self.effects())
    }

    fn effects(&mut self) -> Vec<Effect> {
        std::iter::from_fn(|| self.runner.take_effect()).collect()
    }
}

fn gates(effects: &[Effect], phone: &CallKey) -> Vec<(AudioGate, AudioGate)> {
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::Gate {
                key,
                gate,
                generated_audio_gate,
            } = effect
            else {
                return None;
            };
            (key == phone).then_some((*gate, *generated_audio_gate))
        })
        .collect()
}

fn started(effects: &[Effect], phone: &CallKey) -> Vec<(MediaTaskToken, String)> {
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::PlayMedia {
                owner: MediaOwner::Channel(key),
                token,
                media: MediaUri::Sound(sound),
                ..
            } = effect
            else {
                return None;
            };
            (key == phone).then(|| (*token, sound.as_str().to_owned()))
        })
        .collect()
}

fn stopped(effects: &[Effect]) -> Vec<MediaTaskToken> {
    effects
        .iter()
        .filter_map(|effect| {
            let Effect::ControlPlayback {
                token,
                operation: PlaybackControl::Stop,
            } = effect
            else {
                return None;
            };
            Some(*token)
        })
        .collect()
}

const HELD: (AudioGate, AudioGate) = (AudioGate::Closed, AudioGate::Open);
const TALKING: (AudioGate, AudioGate) = (AudioGate::Open, AudioGate::Open);

#[test]
fn a_held_person_hears_the_sound_again_and_again_until_the_app_resumes() -> Result<(), ControlError>
{
    for side in [CallSide::Source, CallSide::Destination] {
        let mut pair = connected()?;
        let phone = match side {
            CallSide::Source => pair.source.clone(),
            CallSide::Destination => pair.destination.clone(),
        };
        let held = pair.hold(side)?.effects;
        assert_eq!(held.len(), 2);
        assert_eq!(gates(&held, &phone), [HELD]);
        let [(first, sound)] = started(&held, &phone).try_into().map_err(|_| absent())?;
        assert_eq!(sound, "hold");

        let repeated = pair.finish(&phone, first, PlaybackCompletion::Completed)?;
        assert_eq!(repeated.len(), 1);
        let [(second, sound)] = started(&repeated, &phone)
            .try_into()
            .map_err(|_| absent())?;
        assert_eq!(sound, "hold");
        assert_ne!(second, first);

        let resumed = pair.resume(side)?.effects;
        assert_eq!(resumed.len(), 2);
        assert_eq!(gates(&resumed, &phone), [TALKING]);
        assert_eq!(stopped(&resumed), [second]);
        for completion in [PlaybackCompletion::Completed, PlaybackCompletion::Failed] {
            assert!(pair.finish(&phone, second, completion)?.is_empty());
        }
    }
    Ok(())
}

fn absent() -> ControlError {
    ControlError::Invalid("Missing hold sound")
}

#[test]
fn repeating_a_hold_or_a_resume_changes_nothing() -> Result<(), ControlError> {
    let mut pair = connected()?;
    assert!(pair.resume(CallSide::Source)?.effects.is_empty());
    assert_eq!(pair.hold(CallSide::Source)?.effects.len(), 2);
    assert!(pair.hold(CallSide::Source)?.effects.is_empty());
    assert_eq!(pair.resume(CallSide::Source)?.effects.len(), 2);
    assert!(pair.resume(CallSide::Source)?.effects.is_empty());
    Ok(())
}

#[test]
fn a_hold_without_a_playable_sound_is_silent() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    let side = CallSide::Source;
    let silent = pair.request(MediaRequest::Hold { side, sound: None })?;
    assert_eq!(gates(&silent.effects, &source), [HELD]);
    assert_eq!(silent.effects.len(), 1);
    assert_eq!(pair.resume(side)?.effects.len(), 1);

    let held = pair.hold(side)?.effects;
    let [(token, _)] = started(&held, &source).try_into().map_err(|_| absent())?;
    assert!(pair
        .finish(&source, token, PlaybackCompletion::Failed)?
        .is_empty());
    let resumed = pair.resume(side)?.effects;
    assert_eq!(gates(&resumed, &source), [TALKING]);
    assert_eq!(resumed.len(), 1);
    Ok(())
}

#[test]
fn a_hold_waits_for_an_earlier_sound_and_refuses_a_later_one() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    let side = CallSide::Source;
    let notice = || -> Result<MediaRequest, ControlError> {
        let sound = sound("notice")?;
        Ok(MediaRequest::Play { side, sound })
    };
    let playing = pair.request(notice()?)?.effects;
    let [(earlier, _)] = started(&playing, &source)
        .try_into()
        .map_err(|_| absent())?;
    let held = pair.hold(side)?.effects;
    assert_eq!(gates(&held, &source), [HELD]);
    assert!(started(&held, &source).is_empty());
    assert!(matches!(
        pair.request(notice()?),
        Err(ControlError::Conflict(_))
    ));
    let music = pair.finish(&source, earlier, PlaybackCompletion::Completed)?;
    assert_eq!(started(&music, &source).len(), 1);

    pair.resume(side)?;
    pair.request(notice()?)?;
    Ok(())
}

#[test]
fn resuming_before_the_sound_starts_never_plays_it() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    let side = CallSide::Source;
    let sound = sound("notice")?;
    let playing = pair.request(MediaRequest::Play { side, sound })?.effects;
    let [(earlier, _)] = started(&playing, &source)
        .try_into()
        .map_err(|_| absent())?;
    pair.hold(side)?;
    let resumed = pair.resume(side)?.effects;
    assert_eq!(gates(&resumed, &source), [TALKING]);
    assert!(stopped(&resumed).is_empty());
    assert!(pair
        .finish(&source, earlier, PlaybackCompletion::Completed)?
        .is_empty());
    Ok(())
}

#[test]
fn holding_again_waits_for_the_stopped_sound() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    let side = CallSide::Source;
    let held = pair.hold(side)?.effects;
    let [(first, _)] = started(&held, &source).try_into().map_err(|_| absent())?;
    assert_eq!(stopped(&pair.resume(side)?.effects), [first]);
    let again = pair.hold(side)?.effects;
    assert_eq!(gates(&again, &source), [HELD]);
    assert!(started(&again, &source).is_empty());
    let music = pair.finish(&source, first, PlaybackCompletion::Failed)?;
    let [(second, _)] = started(&music, &source).try_into().map_err(|_| absent())?;
    assert_eq!(stopped(&pair.resume(side)?.effects), [second]);
    Ok(())
}

#[test]
fn losing_the_event_stream_returns_both_people_to_the_call() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let phones = [pair.source.clone(), pair.destination.clone()];
    let mut tokens = Vec::new();
    for (phone, side) in phones.iter().zip([CallSide::Source, CallSide::Destination]) {
        let held = pair.hold(side)?.effects;
        tokens.extend(started(&held, phone).into_iter().map(|(token, _)| token));
    }
    pair.runner.settle(4)?;
    assert!(pair.effects().is_empty());

    let (_, unused) = tokio::sync::mpsc::channel(1);
    drop(std::mem::replace(&mut pair.events, unused));
    pair.runner.settle(5)?;
    let ended = pair.effects();
    for phone in &phones {
        assert_eq!(gates(&ended, phone), [TALKING]);
    }
    assert_eq!(stopped(&ended), tokens);
    pair.runner.settle(6)?;
    assert!(pair.effects().is_empty());
    assert!(matches!(
        pair.hold(CallSide::Source),
        Err(ControlError::Conflict(_))
    ));
    Ok(())
}

#[test]
fn a_full_turn_delays_the_end_of_a_lost_hold() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    pair.hold(CallSide::Source)?;
    assert_eq!(pair.runner.wake()?, Wake::Idle);
    let (_, unused) = tokio::sync::mpsc::channel(1);
    drop(std::mem::replace(&mut pair.events, unused));
    assert_eq!(pair.runner.wake()?, Wake::Now);
    while pair.runner.effect_room() > 3 {
        let key = source.clone();
        pair.runner.emit_effect(Effect::Ring { key })?;
    }
    pair.runner.settle(4)?;
    assert!(gates(&pair.effects(), &source).is_empty());
    assert_eq!(pair.runner.wake()?, Wake::Now);
    pair.runner.settle(5)?;
    assert_eq!(gates(&pair.effects(), &source), [TALKING]);
    assert_eq!(pair.runner.wake()?, Wake::Idle);
    Ok(())
}

#[test]
fn removing_the_media_permission_ends_the_hold() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    pair.hold(CallSide::Source)?;
    super::media_settings::replace(&mut pair.runner, true)?;
    pair.runner.settle(4)?;
    assert!(pair.effects().is_empty());
    super::media_settings::replace(&mut pair.runner, false)?;
    assert!(matches!(
        pair.resume(CallSide::Source),
        Err(ControlError::Forbidden)
    ));
    pair.runner.settle(5)?;
    let ended = pair.effects();
    assert_eq!(gates(&ended, &source), [TALKING]);
    assert_eq!(stopped(&ended).len(), 1);
    Ok(())
}

#[test]
fn a_replacement_stream_keeps_the_hold() -> Result<(), ControlError> {
    let mut pair = connected()?;
    pair.hold(CallSide::Source)?;
    let replacement = pair.runner.open_app_at(&desk()?, 4)?;
    pair.events = replacement;
    pair.runner.settle(5)?;
    assert!(pair.effects().is_empty());
    assert_eq!(pair.resume(CallSide::Source)?.effects.len(), 2);
    Ok(())
}

#[test]
fn a_transfer_ends_the_hold_of_the_remaining_person() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let destination = pair.destination.clone();
    let held = pair.hold(CallSide::Destination)?.effects;
    let [(token, _)] = started(&held, &destination)
        .try_into()
        .map_err(|_| absent())?;
    let source = pair.source.clone();
    super::super::number_tests::transfer(&mut pair.runner, &source, "103")?;
    let moved = pair.effects();
    assert_eq!(gates(&moved, &destination), [TALKING]);
    assert_eq!(stopped(&moved), [token]);
    assert!(pair
        .finish(&destination, token, PlaybackCompletion::Completed)?
        .is_empty());
    Ok(())
}

#[test]
fn a_failed_transfer_returns_a_held_phone_to_the_original_call() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    pair.hold(CallSide::Source)?;
    super::super::number_tests::transfer(&mut pair.runner, &source, "103")?;
    let moved = pair.effects();
    assert_eq!(gates(&moved, &source), [TALKING]);
    assert_eq!(stopped(&moved).len(), 1);
    Ok(())
}

#[test]
fn a_hangup_during_a_hold_leaves_no_sound_behind() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    let held = pair.hold(CallSide::Source)?.effects;
    let [(token, _)] = started(&held, &source).try_into().map_err(|_| absent())?;
    let key = pair.destination.clone();
    pair.runner
        .apply_signal(Signal::Terminated { key, cause: 16 }, 4)?;
    assert!(pair
        .effects()
        .iter()
        .any(|effect| matches!(effect, Effect::Release { key } if *key == source)));
    assert!(pair
        .finish(&source, token, PlaybackCompletion::Completed)?
        .is_empty());
    assert_eq!(pair.runner.control.call_slots().active, 0);
    Ok(())
}

#[test]
fn a_full_turn_refuses_a_hold_without_muting_the_call() -> Result<(), ControlError> {
    let mut pair = connected()?;
    let source = pair.source.clone();
    for _ in 1..super::super::TURN_EFFECTS {
        let key = source.clone();
        pair.runner.emit_effect(Effect::Ring { key })?;
    }
    assert!(matches!(
        pair.hold(CallSide::Source),
        Err(ControlError::Capacity)
    ));
    pair.effects();
    assert_eq!(
        gates(&pair.hold(CallSide::Source)?.effects, &source),
        [HELD]
    );
    Ok(())
}
