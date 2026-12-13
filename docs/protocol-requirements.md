# Interpret the signaling and media requirements

Start with a call path in the [phone contract](compatibility.md).
Identify the endpoint, the message direction, the transaction, the dialog, and the state before the message.
Describe the result a phone can observe and the state a rejected request must preserve.

Read the governing section in context.
Follow updates and replacements in the [RFC index](https://www.rfc-editor.org/rfc-index.html) and check the [errata](https://www.rfc-editor.org/errata.php).
Record the correction and its status when an erratum affects the decision.
[Verified erratum 3818](https://www.rfc-editor.org/errata/eid3818) clarifies that rejecting an offer restores the prior session state under [RFC 3264 section 4](https://www.rfc-editor.org/rfc/rfc3264.html#section-4).

Read the conventions for key words in each document.
[RFC 2119](https://www.rfc-editor.org/rfc/rfc2119) distinguishes obligations, recommendations, and options.
[RFC 8174](https://www.rfc-editor.org/rfc/rfc8174) clarifies capitalization and explains how ordinary prose can also impose requirements.
Explain the consequences of departing from a recommendation.
Identify local policy, implementation limits, and informational guidance.

Write a wire test whose expected result distinguishes competing interpretations before changing the implementation.
Check the opposite endpoint and a message just outside the rule's scope.
Choose literal expected messages independently of the production encoder.
Try both event orders when input arrives at a timer deadline.
Check the negotiated session independently of received audio.

State the property of the production decision and its assumptions in the [core verification guide](core-verification.md).
Exercise each alternative in the proof and check the adapter with actual messages.
A proof can establish a consequence of a chosen interpretation within its bounds.
Reviewers still need to compare the interpretation with the primary text.

Use [Asterisk 22.9.0](reference-comparisons.md) to measure interoperability.
Document a difference with a reason, a source, and a test.
Keep the observed reference result separate from the rule for Rusterisk.

## Transfer requests

An in-dialog `REFER` asks Rusterisk to act on a target.
[RFC 3515 section 2.4.2](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.2) requires exactly one `Refer-To` value.
A missing or repeated value produces `400`.
[RFC 7647 section 5](https://www.rfc-editor.org/rfc/rfc7647.html#section-5) updates the acceptance rule.
Rusterisk sends `200 OK` with a `Contact` and [replays the same reply](../crates/sip/tests/refer_reply_cache.rs) for a matching retransmission.
The [comparison phone](../crates/server/tests/sip_transfer/observations.rs) treats a received `202` like `200`.
A provisional `100` leaves acceptance open.
The transfer result, the original dialog, and the audio each need a separate observation.

The supported path shares a dialog with an older peer.
[RFC 7647 sections 3 and 4](https://www.rfc-editor.org/rfc/rfc7647.html#section-3) require a [Globally Routable User Agent URI](https://www.rfc-editor.org/rfc/rfc5627.html) for a notifier and support for `Target-Dialog` at the recipient.
An issuer that might create a subscription must use a separate dialog unless the peer omits the `GRUU` from its contact.
A peer can still create a subscription when the request includes `norefersub`.
Rusterisk lacks `GRUU` routing and `Target-Dialog` processing.
An out-of-dialog transfer receives `501` and an unknown tagged dialog receives `481`.

### Waiting for acceptance

[RFC 4320 section 4.1](https://www.rfc-editor.org/rfc/rfc4320.html#section-4.1) permits only `100` as a provisional response to a non-INVITE request.
Rusterisk uses the default [Timer E](https://www.rfc-editor.org/rfc/rfc3261.html#section-17.1.2.2) intervals of 500, 1000, and 2000 milliseconds before the interval reaches four seconds.
After 3500 milliseconds with no reply the server must send `100 Trying` on any transport.
The rule forbids an earlier provisional response over the User Datagram Protocol (UDP).
Rusterisk uses the same delay on reliable transports.
The [timing tests](../crates/sip/tests/refer_dialog/cleanup.rs) check the [Timestamp](https://www.rfc-editor.org/rfc/rfc3261.html#section-8.2.6.1) and the cached response on retry.

Rusterisk stops waiting for a transfer decision at 31.5 seconds and returns `503`.
The local limit reserves 500 milliseconds before the default Timer F.
[RFC 4320 section 4.2](https://www.rfc-editor.org/rfc/rfc4320.html#section-4.2) forbids a `408` response to a non-INVITE transaction at a stateful element.
A target timeout before acceptance can produce `504`.
After acceptance a notification can report `408` for the target invitation in its body.
