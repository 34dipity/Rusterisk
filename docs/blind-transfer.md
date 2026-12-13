# Transfer a call and recover the original conversation

A desk phone can transfer a caller directly or consult the target first.
For a direct transfer, keep the original call open until the target answers if the phone offers that choice.
A phone that ends its original dialog immediately gives up the opportunity to resume that dialog.
For an attended transfer, put the caller on hold, talk to the target, and then complete the transfer.
End the consultation to cancel and resume the held call.

## Direct transfer

The [shared comparison](reference-comparisons.md) starts with Alice calling Bob.
Alice requests a transfer to Charlie with an in-dialog `REFER`.
The authenticated extension selects the route even when Alice displays a different caller number.
Rusterisk accepts the request with `200 OK`.
The [comparison phone](protocol-requirements.md#transfer-requests) accepts both `200` and `202` under [RFC 7647 section 5](https://www.rfc-editor.org/rfc/rfc7647.html#section-5).
Charlie can still reject the call.
[RFC 5589 section 5](https://www.rfc-editor.org/rfc/rfc5589.html#section-5) distinguishes acceptance from session termination.

In the comparison, Alice sends `BYE` before Charlie answers.
Bob and Charlie must hear each other after Alice leaves.
The test checks audio in both directions before and after transfer and a final `NOTIFY` with `SIP/2.0 200 OK`.
Both servers can report the result after Alice has left.
Rusterisk sends an initial notification before Charlie answers.
In the Asterisk 22.9.0 comparison, the first notification arrived after the answer.
Rusterisk includes an event identifier and Asterisk omits it.
[RFC 3515 section 2.4.6](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.6) makes the first identifier optional.

## Attended transfer

The comparison establishes both calls before a `REFER` with `Replaces`.
The two remaining participants exchange known signals as the transferor's dialogs end.
After both dialogs end, the test changes both signals and checks fresh audio at each receiver.
Separate Rusterisk tests end the call from each side, check signaling across two listeners and track the same call ID across the transfer.

## Recovery

When both original participants stay connected, Rusterisk can reconnect the pair after a failed direct transfer as described in [RFC 5589 section 6.3](https://www.rfc-editor.org/rfc/rfc5589.html#section-6.3).
The [recovery tests](../crates/server/tests/sip_call/transfer_recovery.rs) check busy and unanswered targets and a cancelled consultation.
The desk resumes the held call and both phones must receive fresh signals.
A new call must also succeed.
The [transfer retry test](../crates/server/tests/sip_transfer/attended.rs) starts with an attended transfer.
Bob tries to transfer Charlie back to the first phone, which returns `486 Busy Here`.
Bob and Charlie exchange fresh signals before Bob retries on the same dialog.
The next `NOTIFY` sequence identifies the second request as required by [RFC 3515 section 2.4.6](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.6).
The first phone answers and exchanges fresh signals with Charlie.
The app tracks one call ID through both attempts.
The test binds the media ports again after shutdown.
The recovery tests run on Rusterisk alone.

The tested calls have two participants.
The tests exclude out-of-dialog transfers, direct replacement through an initial `INVITE` and transfers across secure signaling domains.
