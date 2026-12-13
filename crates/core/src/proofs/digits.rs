use crate::DtmfDigit;

#[kani::proof]
#[kani::unwind(2)]
fn dtmf_events_and_symbols_match_the_telephone_event_table() {
    // RFC 4733, Section 3.2, Table 3.
    let table = b"0123456789*#ABCD";
    let event: u8 = kani::any();
    let digit = DtmfDigit::from_event(event);
    let expected = table.get(usize::from(event)).copied().map(char::from);
    assert!(digit.map(DtmfDigit::symbol) == expected);
    if let Some(digit) = digit {
        assert!(digit.event() == event);
        assert!(DtmfDigit::from_symbol(digit.symbol()) == Some(digit));
    }
    let symbol: char = kani::any();
    let decoded = DtmfDigit::from_symbol(symbol);
    assert!(decoded.is_some() == matches!(symbol, '0'..='9' | '*' | '#' | 'A'..='D'));
    if let Some(digit) = decoded {
        assert!(digit.symbol() == symbol);
        assert!(DtmfDigit::from_event(digit.event()) == Some(digit));
    }
    kani::cover!(event < 10 && digit.is_some());
    kani::cover!(event == 10 && digit == Some(DtmfDigit::Star));
    kani::cover!(event == 11 && digit == Some(DtmfDigit::Hash));
    kani::cover!(event == 15 && digit == Some(DtmfDigit::D));
    kani::cover!(digit.is_none() && !symbol.is_ascii() && decoded.is_none());
}

#[kani::proof]
#[kani::unwind(10)]
fn every_requested_key_must_be_supported_before_admission() {
    use crate::{DtmfError, DtmfOutbox, DtmfTiming};
    let events: u16 = kani::any();
    let left = kani::any::<u8>() % 16;
    let right = kani::any::<u8>() % 16;
    let required = (1_u16 << left) | (1_u16 << right);
    let (Some(first), Some(second), Ok(timing)) = (
        DtmfDigit::from_event(left),
        DtmfDigit::from_event(right),
        DtmfTiming::new(0, 100, 100, 0),
    ) else {
        assert!(false, "valid telephone events and timing");
        return;
    };
    let ready = DtmfOutbox::new(events);
    assert!(ready.is_ok() == (events != 0));
    kani::cover!(events == 0 && ready.is_err());
    let Ok(mut outbox) = ready else { return };
    let command = outbox.admit(&[first, second], timing);
    assert!(command.is_ok() == (events & required == required));
    if let Err(error) = command {
        assert!(error == DtmfError::Unsupported);
        assert!(outbox.admit(&[first], timing).is_ok() == (events & (1_u16 << left) != 0));
    }
    kani::cover!(left == right && command.is_ok());
    kani::cover!(left != right && events == required && command.is_ok());
    kani::cover!(events == (1_u16 << left) && command.is_err());
    kani::cover!(events == (1_u16 << right) && command.is_err());
}

#[kani::proof]
#[kani::unwind(3)]
fn clock_overflow_never_consumes_a_tone() {
    use crate::{DtmfError, DtmfSequence, DtmfTiming, DtmfTone, Wake};
    let now: u64 = kani::any();
    let before = kani::any::<u32>().min(5000);
    let duration = kani::any::<u32>().clamp(1, 5000);
    let between = kani::any::<u32>().min(5000);
    let after = kani::any::<u32>().min(5000);
    let last: bool = kani::any();
    let keys = [DtmfDigit::Hash, DtmfDigit::Star];
    let count = if last { 1 } else { 2 };
    let Ok(mut sequence) = DtmfTiming::new(before, between, duration, after)
        .and_then(|timing| DtmfSequence::new(&keys[..count], timing))
    else {
        assert!(false, "valid keypad request");
        return;
    };
    if before != 0 {
        assert!(sequence.advance(0) == Ok(None));
        assert!(sequence.wake() == Wake::At(u64::from(before)));
    }
    let initial = sequence;
    let tone = sequence.advance(now);
    let delay = u64::from(duration) + u64::from(if last { after } else { between });
    if now < u64::from(before) {
        assert!(tone == Ok(None));
        assert!(sequence.unchanged_from(&initial));
    } else if now > u64::MAX - delay {
        assert!(tone == Err(DtmfError::Clock));
        assert!(sequence.unchanged_from(&initial));
    } else {
        assert!(
            tone == Ok(Some(DtmfTone {
                digit: keys[0],
                duration_ms: duration
            }))
        );
        assert!(sequence.wake() == Wake::At(now + delay));
    }
    sequence.cancel();
    assert!(sequence.finished() && sequence.wake() == Wake::Idle);
    assert!(sequence.advance(kani::any()) == Ok(None));
    kani::cover!(before == 0 && tone.is_err());
    kani::cover!(before > 0 && tone.is_err());
    kani::cover!(tone.is_ok() && now == u64::MAX - delay && last);
    kani::cover!(!last && matches!(tone, Ok(Some(_))));
}

fn fill_and_reuse(index: usize, cancel: bool) -> Result<(), crate::DtmfError> {
    use crate::{DtmfError, DtmfOutbox, DtmfTiming};
    let mut outbox = DtmfOutbox::new(1)?;
    let timing = DtmfTiming::new(0, 100, 100, 0)?;
    let digits = [DtmfDigit::Zero];
    let first = outbox.admit(&digits, timing)?;
    let mut tokens = [first.token; 8];
    for slot in &mut tokens[1..] {
        *slot = outbox.admit(&digits, timing)?.token;
    }
    assert!(matches!(
        outbox.admit(&digits, timing),
        Err(DtmfError::Capacity)
    ));
    let stale = tokens[index];
    assert!(outbox.finish(stale));
    let replacement = outbox.admit(&digits, timing)?.token;
    assert!(stale != replacement);
    tokens[index] = replacement;
    assert!(!outbox.finish(stale));
    assert!(matches!(
        outbox.admit(&digits, timing),
        Err(DtmfError::Capacity)
    ));
    if cancel {
        outbox.cancel();
    }
    for token in tokens {
        assert!(outbox.finish(token) != cancel);
        assert!(!outbox.finish(token));
    }
    outbox.cancel();
    assert!(matches!(
        outbox.admit(&digits, timing),
        Err(DtmfError::Ended)
    ));
    Ok(())
}

#[kani::proof]
#[kani::unwind(10)]
fn stale_tone_completions_never_free_a_reused_slot() {
    let index = kani::any::<usize>() % 8;
    let cancel: bool = kani::any();
    let result = fill_and_reuse(index, cancel);
    assert!(result.is_ok());
    kani::cover!(result.is_ok() && index == 0 && !cancel);
    kani::cover!(result.is_ok() && index == 7 && !cancel);
    kani::cover!(result.is_ok() && index == 4 && cancel);
}

#[kani::proof]
#[kani::unwind(2)]
fn recording_stop_keys_accept_only_the_configured_events() {
    use crate::RecordingStopKey;
    let event = kani::any::<u8>() % 16;
    let Some(digit) = DtmfDigit::from_event(event) else {
        assert!(false, "all negotiated keypad events have digits");
        return;
    };
    assert!(RecordingStopKey::default() == RecordingStopKey::None);
    assert!(!RecordingStopKey::None.accepts(digit));
    assert!(RecordingStopKey::Any.accepts(digit));
    assert!(RecordingStopKey::Star.accepts(digit) == (event == 10));
    assert!(RecordingStopKey::Hash.accepts(digit) == (event == 11));
    kani::cover!(event == 10 && !RecordingStopKey::Hash.accepts(digit));
    kani::cover!(event == 11 && !RecordingStopKey::Star.accepts(digit));
    kani::cover!(event == 15 && RecordingStopKey::Any.accepts(digit));
}

fn finish_from_sender(
    owner: u64,
    sender: Option<u64>,
    later: bool,
) -> Result<(), crate::DtmfError> {
    use crate::{CallHandle, DtmfOutbox, DtmfTiming};
    let timing = DtmfTiming::new(0, 100, 100, 0)?;
    let digits = [DtmfDigit::Zero];
    let mut receiver = DtmfOutbox::for_call(CallHandle::new(owner), 1)?;
    let mut source = match sender {
        Some(call) => DtmfOutbox::for_call(CallHandle::new(call), 1)?,
        None => DtmfOutbox::new(1)?,
    };
    if later {
        let first = source.admit(&digits, timing)?.token;
        assert!(source.finish(first));
    }
    let pending = receiver.admit(&digits, timing)?.token;
    let notice = source.admit(&digits, timing)?.token;
    let matches = sender == Some(owner) && !later;
    assert!((pending == notice) == matches);
    assert!(receiver.finish(notice) == matches);
    assert!(receiver.finish(pending) != matches);
    assert!(!receiver.finish(notice));
    assert!(!receiver.finish(pending));
    Ok(())
}

#[kani::proof]
#[kani::unwind(10)]
fn tone_completions_require_both_the_call_generation_and_sequence() {
    let owner: u64 = kani::any();
    let sender: Option<u64> = kani::any();
    let later: bool = kani::any();
    let completed = finish_from_sender(owner, sender, later);
    assert!(completed.is_ok());
    kani::cover!(sender == Some(owner) && !later);
    kani::cover!(sender == Some(owner) && later);
    kani::cover!(sender == Some(1) && owner == 65 && !later);
    kani::cover!(sender.is_none() && owner == 0 && !later);
    kani::cover!(sender == Some(u64::MAX) && owner == 0 && !later);
}
#[kani::proof]
#[kani::unwind(33)]
fn admission_requires_every_key_in_a_full_command() {
    use crate::{DtmfError, DtmfOutbox, DtmfTiming, Wake};
    let keys: [DtmfDigit; 32] = kani::any();
    let len = usize::from(kani::any::<u8>() & 31) + 1;
    let digits = &keys[..len];
    let events: u16 = kani::any();
    let mut missing = 0_u32;
    let mut index = 0;
    while index < keys.len() {
        let unsupported = (u32::from(!events) >> keys[index].event()) & 1;
        missing |= unsupported << index;
        index += 1;
    }
    missing &= u32::MAX >> (32 - len);
    let Ok(timing) = DtmfTiming::new(0, 30, 25, 40) else {
        assert!(false, "valid tone timing");
        return;
    };
    let accepted = DtmfOutbox::new(events).and_then(|mut outbox| outbox.admit(digits, timing));
    match accepted {
        Ok(command) => {
            assert!(missing == 0);
            assert!(command.sequence.wake() == Wake::Now);
            assert!(command.sequence.starts_with(digits, timing));
        }
        Err(error) => {
            assert!(missing != 0);
            assert!(error == DtmfError::Unsupported);
        }
    }
    kani::cover!(len == 1 && missing == 0 && events.count_ones() == 1);
    kani::cover!(len == 32 && missing == 0 && keys[0] != keys[31]);
    kani::cover!(len == 32 && missing == 1 << 31);
    kani::cover!(len == 32 && missing == 1 << 16);
    kani::cover!(events == 0 && len == 32 && missing == u32::MAX);
}

#[kani::proof]
#[kani::unwind(33)]
fn every_key_position_obeys_the_send_deadline_and_final_pause() {
    use crate::{DtmfError, DtmfSequence, DtmfTiming, DtmfTone, Wake};
    let (before, between, duration, after) = kani::any::<(u32, u32, u32, u32)>();
    let timing = DtmfTiming::new(before, between, duration, after);
    let valid =
        before <= 5000 && between <= 5000 && (1..=5000).contains(&duration) && after <= 5000;
    assert!(timing.is_ok() == valid);
    let Ok(timing) = timing else { return };
    let keys: [DtmfDigit; 32] = kani::any();
    let len = usize::from(kani::any::<u8>() & 31) + 1;
    let index = usize::from(kani::any::<u8>()).min(len);
    let Ok(source) = DtmfSequence::new(&keys[..len], timing) else {
        assert!(false, "every nonempty in-range command fits");
        return;
    };
    let deadline: u64 = kani::any();
    let now: u64 = kani::any();
    let armed = source.armed_at(index, deadline);
    let mut cancelled = armed;
    cancelled.cancel();
    assert!(cancelled.finished() && cancelled.wake() == Wake::Idle);
    assert!(cancelled.advance(kani::any()) == Ok(None));
    assert!(cancelled.finished() && cancelled.wake() == Wake::Idle);

    let mut actual = armed;
    let result = actual.advance(now);
    let last = index + 1 == len;
    let pause = if last { after } else { between };
    let end = u128::from(now) + u128::from(duration) + u128::from(pause);
    let expected = if now < deadline {
        assert!(result == Ok(None));
        armed
    } else if index == len {
        assert!(result == Ok(None));
        assert!(actual.finished() && actual.wake() == Wake::Idle);
        cancelled
    } else if end > u128::from(u64::MAX) {
        assert!(result == Err(DtmfError::Clock));
        armed
    } else {
        assert!(
            result
                == Ok(Some(DtmfTone {
                    digit: keys[index],
                    duration_ms: duration
                }))
        );
        assert!(actual.wake() == Wake::At(end as u64));
        source.armed_at(index + 1, end as u64)
    };
    assert!(actual.unchanged_from(&expected));
    kani::cover!(len == 32 && index == 0 && matches!(result, Ok(Some(_))));
    kani::cover!(len == 32 && index == 16 && between != after && matches!(result, Ok(Some(_))));
    kani::cover!(
        len == 32 && index == 31 && end == u128::from(u64::MAX) && matches!(result, Ok(Some(_)))
    );
    kani::cover!(len == 32 && index == len && now == deadline && actual.finished());
    kani::cover!(len == 1 && now < deadline && !actual.finished());
    kani::cover!(last && result == Err(DtmfError::Clock));
}

#[kani::proof]
#[kani::unwind(10)]
fn rejected_commands_preserve_pending_tones_and_the_next_token() {
    use crate::{CallHandle, DtmfError, DtmfOutbox, DtmfTiming};

    let handle = CallHandle::new(kani::any());
    let digit = kani::any::<DtmfDigit>();
    let excluded = digit.event() ^ (1 + kani::any::<u8>() % 15);
    let Some(unsupported) = DtmfDigit::from_event(excluded) else {
        assert!(false, "a four-bit telephone event must have a key");
        return;
    };
    let events = (kani::any::<u16>() | 1 << digit.event()) & !(1 << excluded);
    let (Ok(mut actual), Ok(mut control), Ok(timing)) = (
        DtmfOutbox::for_call(handle, events),
        DtmfOutbox::for_call(handle, events),
        DtmfTiming::new(0, 50, 100, 0),
    ) else {
        assert!(false, "one negotiated key and valid timing suffice");
        return;
    };
    let valid = [digit];
    let (Ok(pending), Ok(first)) = (actual.admit(&valid, timing), control.admit(&valid, timing))
    else {
        assert!(false, "the first command fits");
        return;
    };
    assert!(pending.token == first.token);
    let long = [digit; 33];
    let mixed = [digit, unsupported];
    let (keys, reason): (&[DtmfDigit], _) = match kani::any::<u8>() {
        0 => (&[], DtmfError::Empty),
        1 => (&long, DtmfError::Capacity),
        _ => (&mixed, DtmfError::Unsupported),
    };
    assert!(actual.admit(keys, timing).err() == Some(reason));
    let (Ok(retry), Ok(next)) = (actual.admit(&valid, timing), control.admit(&valid, timing))
    else {
        assert!(false, "rejection must leave room for the retry");
        return;
    };
    assert!(retry.token == next.token && retry.token != pending.token);
    assert!(retry.sequence.starts_with(&valid, timing));
    let reverse: bool = kani::any();
    let (a, b) = if reverse {
        (retry.token, pending.token)
    } else {
        (pending.token, retry.token)
    };
    assert!(actual.finish(a));
    assert!(!actual.finish(a));
    assert!(actual.finish(b));
    assert!(!actual.finish(b));
    kani::cover!(reason == DtmfError::Empty && reverse);
    kani::cover!(reason == DtmfError::Empty && !reverse);
    kani::cover!(reason == DtmfError::Capacity && reverse);
    kani::cover!(reason == DtmfError::Capacity && !reverse);
    kani::cover!(reason == DtmfError::Unsupported && reverse && excluded == 15);
    kani::cover!(reason == DtmfError::Unsupported && !reverse && excluded == 0);
    kani::cover!(events == 1 && handle.generation() == u64::MAX);
    kani::cover!(events == 0xfffe && digit == DtmfDigit::D);
}

#[kani::proof]
#[kani::unwind(3)]
fn the_first_tone_waits_for_its_deadline_without_wrapping() {
    use crate::{DtmfError, DtmfSequence, DtmfTiming, DtmfTone, Wake};
    let [before, between, duration, after] = kani::any::<[u32; 4]>();
    let timing = DtmfTiming::new(before, between, duration, after);
    if duration == 0 || before.max(between).max(duration).max(after) > 5000 {
        assert!(timing == Err(DtmfError::Timing));
        kani::cover!(duration == 0 && before == 0 && between == 0 && after == 0);
        kani::cover!(duration == 5001 && before == 0 && between == 0 && after == 0);
        kani::cover!(duration == 1 && before == 5001 && between == 0 && after == 0);
        kani::cover!(duration == 1 && before == 0 && between == 5001 && after == 0);
        kani::cover!(duration == 1 && before == 0 && between == 0 && after == 5001);
        return;
    }
    let Ok(timing) = timing else {
        assert!(false, "all four timing fields fit");
        return;
    };
    assert!(timing.before_ms() == before && timing.between_ms() == between);
    assert!(timing.duration_ms() == duration && timing.after_ms() == after);
    let digit = kani::any::<DtmfDigit>();
    let Ok(mut sequence) = DtmfSequence::new(&[digit], timing) else {
        assert!(false, "one key fits");
        return;
    };
    let initial = sequence;
    let now: u64 = kani::any();
    let outcome = sequence.advance(now);
    let delay = if before == 0 {
        duration + after
    } else {
        before
    };
    let due = u128::from(now) + u128::from(delay);
    if let Ok(deadline) = u64::try_from(due) {
        let tone = DtmfTone {
            digit,
            duration_ms: duration,
        };
        assert!(outcome == Ok((before == 0).then_some(tone)));
        assert!(sequence.wake() == Wake::At(deadline));
        assert!(sequence.unchanged_from(&initial.armed_at(usize::from(before == 0), deadline)));
    } else {
        assert!(outcome == Err(DtmfError::Clock));
        assert!(sequence.unchanged_from(&initial));
        assert!(sequence.advance(now) == Err(DtmfError::Clock));
        assert!(sequence.wake() == Wake::Now && sequence.unchanged_from(&initial));
    }
    kani::cover!(before == 5000 && due == u128::from(u64::MAX));
    kani::cover!(before == 1 && now == u64::MAX);
    kani::cover!(before == 0 && after == 5000 && due == u128::from(u64::MAX));
    kani::cover!(before == 0 && duration == 1 && after == 0 && outcome == Err(DtmfError::Clock));
    kani::cover!(
        now == 0 && before == 5000 && between == 5000 && duration == 5000 && after == 5000
    );
}

#[kani::proof]
#[kani::unwind(10)]
fn a_drained_outbox_issues_each_token_once_until_exhaustion() {
    use crate::{CallHandle, DtmfError, DtmfOutbox, DtmfTiming};
    let call = kani::any::<Option<u64>>().map(CallHandle::new);
    let digit: DtmfDigit = kani::any();
    let events = kani::any::<u16>() | (1 << digit.event());
    let fresh = match call {
        Some(owner) => DtmfOutbox::for_call(owner, events),
        None => DtmfOutbox::new(events),
    };
    assert!(fresh.is_ok_and(|empty| empty.drained_state() == Some((call, events, 0))));

    let completed: u64 = kani::any();
    let Ok(mut outbox) = DtmfOutbox::after_completions(call, events, completed) else {
        assert!(false, "a supported digit keeps the outbox available");
        return;
    };
    assert!(outbox.drained_state() == Some((call, events, completed)));
    let Ok(timing) = DtmfTiming::new(0, 0, 1, 0) else {
        assert!(false, "a one millisecond tone is valid");
        return;
    };
    let result = outbox.admit(&[digit], timing);
    let Some(next) = completed.checked_add(1) else {
        assert!(result == Err(DtmfError::Capacity));
        assert!(outbox.admit(&[digit], timing) == Err(DtmfError::Capacity));
        assert!(outbox.drained_state() == Some((call, events, u64::MAX)));
        kani::cover!(call.is_none() && digit == DtmfDigit::Star);
        kani::cover!(call == Some(CallHandle::new(u64::MAX)) && events == u16::MAX);
        return;
    };
    let Ok(command) = result else {
        assert!(false, "a supported command has room and a fresh number");
        return;
    };
    assert!(command.token.parts() == (call, next));
    assert!(outbox.drained_state().is_none());
    if next == u64::MAX {
        assert!(outbox.admit(&[digit], timing) == Err(DtmfError::Capacity));
    }
    assert!(outbox.finish(command.token));
    assert!(!outbox.finish(command.token));
    if next == u64::MAX {
        assert!(outbox.admit(&[digit], timing) == Err(DtmfError::Capacity));
    }
    assert!(outbox.drained_state() == Some((call, events, next)));
    kani::cover!(completed == 0 && call.is_none());
    kani::cover!(completed == 0 && call == Some(CallHandle::new(0)));
    kani::cover!(next == u64::MAX && call.is_none());
    kani::cover!(next == u64::MAX && call == Some(CallHandle::new(1)));
    kani::cover!(next == u64::MAX && events == 1 << 15);
    kani::cover!(completed == u64::from(u32::MAX) && call.is_some());
    kani::cover!(next == 1_u64 << 63 && digit == DtmfDigit::Hash);
}
