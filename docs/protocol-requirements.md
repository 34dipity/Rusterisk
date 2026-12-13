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
