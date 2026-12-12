import assert from "node:assert/strict";
import test from "node:test";
import { incomingCall, recordingCommand } from "./incoming-call.ts";

await test("routes a native call to Bob without originating another call", (): void => {
	assert.deepEqual(incomingCall("rusterisk", 60000, "visit-42"), {
		path: "calls/visit-42/destination",
		method: "PUT",
		body: { destination: "102" },
	});
	for (const operation of ["record", "stop_recording"] as const) {
		assert.deepEqual(recordingCommand("visit-42", operation), {
			path: "calls/visit-42/media",
			method: "POST",
			body: { operation, name: "browser-known" },
		});
	}
});

await test("uses the control channel only for the reference server", (): void => {
	const command = incomingCall("asterisk", 60000, "visit-42");
	assert.equal(command.method, "POST");
	const request = new URL(command.path, "http://127.0.0.1/ari/");
	assert.equal(request.pathname, "/ari/channels");
	assert.equal(request.searchParams.get("endpoint"), "PJSIP/bob");
	assert.equal(request.searchParams.get("app"), "calls");
	assert.equal(request.searchParams.get("channelId"), "browser-incoming");
	assert.equal(request.searchParams.get("callerId"), "100");
	assert.equal(request.searchParams.get("timeout"), "60");
});

await test("rejects an unknown browser verification server", (): void => {
	assert.throws(
		() => incomingCall("unknown", 60000, "visit-42"),
		/browser verification server/,
	);
});

await test("rounds up an incoming call budget expressed in milliseconds", (): void => {
	const request = new URL(
		incomingCall("asterisk", 60501, "visit-42").path,
		"http://127.0.0.1/",
	);
	assert.equal(request.searchParams.get("timeout"), "61");
});

await test("rejects incoming call budgets outside the common timeout range", (): void => {
	for (const milliseconds of [
		0,
		-1,
		Number.NaN,
		Number.POSITIVE_INFINITY,
		3600001,
	])
		assert.throws(
			() => incomingCall("rusterisk", milliseconds, "visit-42"),
			/incoming call timeout/,
		);
});
