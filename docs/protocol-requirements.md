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

### Transfer notifications

With an implicit subscription, the recipient sends an immediate `NOTIFY`.
The issuer must be ready for a notification before the final response to `REFER`.
[RFC 3515 section 2.4.4](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.4) separates the subscription lifetime from the target request.
Rusterisk can end the subscription without cancelling the target.
When Rusterisk grants suppression under [RFC 4488 section 4](https://www.rfc-editor.org/rfc/rfc4488.html#section-4), the successful reply includes `Refer-Sub: false` and no subscription starts.

[RFC 3515 section 2.4.6](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.6) permits an event identifier on the first transfer and requires one on later transfers in the same dialog.
Rusterisk includes the `REFER` sequence number in every `Event: refer` field as the `id` parameter.
Refresh and cancellation requests must include the identifier.
[RFC 6665 section 8.2.1](https://www.rfc-editor.org/rfc/rfc6665.html#section-8.2.1) compares both the package name and the identifier byte for byte.
The [subscription tests](../crates/sip/tests/refer_dialog/cleanup.rs) check `489` for an unknown package, `403` for an absent `refer` subscription, and `481` for an unknown tagged dialog.

Rusterisk chooses a lifetime of up to 600 seconds.
A refresh must arrive before expiry.
A zero lifetime ends the subscription.
At expiry the last known progress takes precedence over a late result.
The final notification carries `Subscription-State: terminated;reason=noresource` as [RFC 3515 section 2.4.7](https://www.rfc-editor.org/rfc/rfc3515.html#section-2.4.7) requires for transfers.
The package rule takes precedence over the general recommendation of `timeout` in [RFC 6665 section 4.2.1.4](https://www.rfc-editor.org/rfc/rfc6665.html#section-4.2.1.4).

[RFC 3515 section 3.10](https://www.rfc-editor.org/rfc/rfc3515.html#section-3.10) recommends at most one notification per second.
Rusterisk queues ringing during the first second and sends it at most once as a progress update.
A refresh reports current progress.
A terminal result takes priority over queued ringing.
Rusterisk sends refresh and terminal notifications without delay.
A delay could leave the issuer waiting for a transfer that already ended.
Notifications can then arrive less than a second apart.

## Call progress and cancellation

For an outgoing `INVITE`, [RFC 3261 section 21.1](https://www.rfc-editor.org/rfc/rfc3261.html#section-21.1) assigns different meanings to provisional responses.
Only the first `180` triggers the local ringing event.
Trying, forwarding, queueing, and session progress leave room for a later ringing event.
Ringing alone says nothing about an answer or received audio.

A caller that cancels before a provisional response waits to send `CANCEL` as [section 9.1](https://www.rfc-editor.org/rfc/rfc3261.html#section-9.1) requires.
Rusterisk measures the wait for a final reply from the cancellation send time.
The default wait spans 64 times the initial retransmission interval, or 32 seconds.
The [invitation tests](../crates/sip/tests/identity/invite_progress.rs) include a provisional response just before the original transaction deadline.
If a successful final response wins the race with cancellation, Rusterisk acknowledges the reply and ends the unwanted dialog with `BYE`.
A repeated success needs another [acknowledgment](https://www.rfc-editor.org/rfc/rfc3261.html#section-13.2.2.4).

### The first description in a dialog

Rusterisk sends the offer in the initial invitation.
[RFC 3261 section 13.2.1](https://www.rfc-editor.org/rfc/rfc3261.html#section-13.2.1) requires the caller to use the first session description as the answer and ignore later descriptions in responses to the initial `INVITE`.
Rusterisk applies the rule within each dialog, because a forked invitation creates [a separate dialog for each answering phone](https://www.rfc-editor.org/rfc/rfc3261.html#section-13.2.2.4).
The [informational guidance in RFC 6337](https://www.rfc-editor.org/rfc/rfc6337.html#section-3.1.1) explains how a provisional response can preview the answer on one branch.
The preview fixes the media parameters for that dialog.
The call still needs a successful final response with a session body in the supported profile.
An incoming call with [early media](../crates/sip/tests/identity/early_media.rs) repeats the same description on answer.

Each outgoing invitation can track previews for up to 16 distinct remote tags.
A final response on another branch uses its own description.
After overflow Rusterisk preserves known branches and ends a dialog whose first description it can no longer establish.
Rusterisk also acknowledges and ends a dialog when the answer exceeds the local media profile.
Both cases use a local recovery policy.
The rule for an unacceptable offer in a successful reply applies when the initial invitation omitted the offer.

### Session bodies

The supported invitation carries one unencoded `application/sdp` body with a session disposition.
[RFC 3261 section 20.11](https://www.rfc-editor.org/rfc/rfc3261.html#section-20.11) supplies the default disposition for the Session Description Protocol (SDP).
An early session or a body for display serves a different purpose.
The [grammar](https://www.rfc-editor.org/rfc/rfc3261.html#section-25.1) permits spaces around the slash of a media type.
The [header tests](../crates/sip/tests/identity.rs) exercise the full and compact field names.

A nonempty request body needs a [`Content-Type` field](https://www.rfc-editor.org/rfc/rfc3261.html#section-20.15).
Rusterisk returns `400` for a missing type or a duplicate type.
For an unsupported mandatory body, [section 8.2.3](https://www.rfc-editor.org/rfc/rfc3261.html#section-8.2.3) requires `415` and the applicable capability fields.
Rusterisk lists `application/sdp` in `Accept` and `identity` in `Accept-Encoding`.
[RFC 5621](https://www.rfc-editor.org/rfc/rfc5621) describes optional body handling.
Ignoring an unsupported optional body leaves no usable offer in the single-body profile.
Rusterisk returns `488` for a missing offer and preserves established audio on a failed update.

## Audio negotiation

### Direction and hold

The supported profile has one unicast audio stream.
[RFC 8866 section 6.7](https://www.rfc-editor.org/rfc/rfc8866.html#section-6.7) permits one direction at session level and one at media level.
A media direction overrides a session direction.
Rusterisk uses the recommended `sendrecv` default when both are absent.
The [parser](../crates/sip/tests/media_directions.rs) and the [WebRTC transport](../crates/server/tests/webrtc_audio.rs) exercise both scopes.

An endpoint describes its own permissions.
Under [RFC 3264 section 6.1](https://www.rfc-editor.org/rfc/rfc3264.html#section-6.1), the answerer may send only if the offerer can receive and may receive only if the offerer can send.
A `sendonly` offer permits `recvonly` or `inactive`.
A `recvonly` offer permits `sendonly` or `inactive`.
An inactive offer permits only an inactive answer.
A bidirectional offer permits all four answers.
The [signaling tests](../crates/sip/tests/webrtc_signaling/direction.rs) cover all 16 pairs.

Rusterisk chooses the full reciprocal direction by default.
A peer can resume after a hold while local audio restrictions stay in effect.
A stricter local answer limits the peer on later updates.
The local policy follows the [hold guidance in RFC 6337](https://www.rfc-editor.org/rfc/rfc6337.html#section-5.3).
The [call tests](../crates/server/tests/webrtc_sip.rs) check received speech after a direction change.

[RFC 3264 section 8](https://www.rfc-editor.org/rfc/rfc3264.html#section-8) requires the same description for the same origin version.
A changed offer increments the version by one.
Rusterisk supports direction changes with the same address, port, payload mappings, and media parameters.
An unsupported update leaves the active session intact.
A repeated offer preserves any limits on the negotiated codec and keypad events.

### Connection addresses

[RFC 8866 section 5.7](https://www.rfc-editor.org/rfc/rfc8866.html#section-5.7) gives a media connection precedence over the session connection.
Rusterisk refuses a valid multicast address only when the audio stream uses it.
An IPv4 multicast address needs a lifetime, and Rusterisk rejects a description that omits it on any connection line.
[RFC 6157 section 4.1](https://www.rfc-editor.org/rfc/rfc6157.html#section-4.1) requires the applicable address family to match across the offer and answer.
The signaling socket can use a different family.
The [address tests](../crates/sip/tests/media_connections.rs) distinguish IPv4 and IPv6 literals from multicast addresses and missing destinations.

For plain media, `0.0.0.0` defers the destination under [RFC 3264 section 8.4](https://www.rfc-editor.org/rfc/rfc3264.html#section-8.4).
Rusterisk recognizes a name under `.invalid` for the corresponding IPv6 case.
The [transport](../crates/server/src/rtp/control_tests.rs) sends no speech, keypad events, or control reports to a missing destination.
A direction still applies to the stream.
Rusterisk declines an address change during a call.

Interactive Connectivity Establishment (ICE) has separate [rules for placeholders](https://www.rfc-editor.org/rfc/rfc8839.html#section-4.3).
An offer can use `::` or `0.0.0.0` with port `9`.
The browser transport can still use a candidate pair.

### Speech and keypad events

Each payload number can have at most one [`rtpmap`](https://www.rfc-editor.org/rfc/rfc8866.html#section-6.6) and one [`fmtp`](https://www.rfc-editor.org/rfc/rfc8866.html#section-6.15) in the media description.
An explicit mapping takes precedence over a [default payload binding](https://www.rfc-editor.org/rfc/rfc3551.html#section-3).
The [mapping tests](../crates/sip/tests/rtp_mappings.rs) include the [Opus rule](https://www.rfc-editor.org/rfc/rfc7587.html#section-7).
Even mono speech uses `opus/48000/2` in SDP.

A two-way answer can list formats outside the offer under [RFC 3264 section 6.1](https://www.rfc-editor.org/rfc/rfc3264.html#section-6.1).
Rusterisk [chooses speech](../crates/sip/tests/webrtc_signaling/direction.rs) from the formats common to both descriptions.
The transport uses one payload number per format in both directions.
The protocol also permits different payload numbers by direction.
An answer with only asymmetric mappings falls outside the supported profile.

[RFC 4733 section 2.5.1.1](https://www.rfc-editor.org/rfc/rfc4733.html#section-2.5.1.1) limits a sender to the events its receiver lists.
Rusterisk assumes support for events 0 through 15 when the list is absent.
For bidirectional keypad input Rusterisk uses the intersection of both event sets at the same payload number and clock rate.
The [browser transport tests](../crates/server/tests/webrtc_telephone.rs) cover sparse event sets and a change of payload number.
Speech can proceed without a common keypad format.
