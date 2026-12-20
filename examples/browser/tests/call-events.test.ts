import assert from "node:assert/strict";
import test from "node:test";
import { callIds, cancelled, incoming } from "./call-events.ts";

const snapshot = '{"event":"snapshot","calls":[]}\n';
const invitation =
	'{"event":"incoming","call":{"id":"visit-42","number":"100","state":"awaiting_destination"}}\n';

function events(...chunks: string[]): Response {
	return new Response(
		new ReadableStream<Uint8Array>({
			start(controller: ReadableStreamDefaultController<Uint8Array>): void {
				for (const chunk of chunks)
					controller.enqueue(new TextEncoder().encode(chunk));
				controller.close();
			},
		}),
		{ headers: { "content-type": "application/x-ndjson" } },
	);
}

await test("selects the delegated call across arbitrary line boundaries", async (): Promise<void> => {
	const stream = events(
		snapshot.slice(0, 7),
		snapshot.slice(7) + invitation.slice(0, 19),
		invitation.slice(19),
	);
	let started = false;
	assert.equal(
		await incoming(
			stream,
			async (): Promise<void> => {
				started = true;
				await Promise.resolve();
			},
			(): Promise<void> => Promise.resolve(),
		),
		"visit-42",
	);
	assert.ok(started);
	assert.equal(stream.body?.locked, false);
});

await test("lists current calls without consuming later notifications", async (): Promise<void> => {
	assert.deepEqual(
		await callIds(
			events(`{"event":"snapshot","calls":[{"id":"visit-1"}]}\n${invitation}`),
		),
		["visit-1"],
	);
	await assert.rejects(callIds(events(invitation)));
	await assert.rejects(callIds(events(snapshot.trimEnd())));
	await assert.rejects(callIds(events("x".repeat(65537))));
	await assert.rejects(
		callIds(events('{"event":"snapshot","calls":[{"id":".."}]}\n')),
	);
});

await test("rejects a fallback instead of treating it as a destination choice", async (): Promise<void> => {
	await assert.rejects(
		incoming(
			events(snapshot, invitation.replace("awaiting_destination", "ringing")),
			(): Promise<void> => Promise.resolve(),
			(): Promise<void> => Promise.reject(new Error("Unexpected choice")),
		),
	);
});

await test("keeps the notification stream open until the choice is accepted", async (): Promise<void> => {
	const stream = events(snapshot, invitation);
	let chosen = "";
	await incoming(
		stream,
		(): Promise<void> => Promise.resolve(),
		(id: string): Promise<void> => {
			assert.ok(stream.body?.locked);
			chosen = id;
			return Promise.resolve();
		},
	);
	assert.equal(chosen, "visit-42");
	assert.equal(stream.body?.locked, false);
});

await test("keeps the notification stream open until the cancelled call ends", async (): Promise<void> => {
	const ended =
		'{"event":"updated","call":{"id":"visit-42","number":"100","state":"ended"}}\n';
	const resolved = (): Promise<void> => Promise.resolve();
	const stream = events(
		snapshot,
		invitation,
		ended.replace("visit-42", "visit-7"),
		ended,
	);
	let cancelledCall = "";
	assert.equal(
		await cancelled(stream, resolved, (id: string): Promise<void> => {
			assert.ok(stream.body?.locked);
			cancelledCall = id;
			return Promise.resolve();
		}).catch((error: unknown): string => String(error)),
		"visit-42",
	);
	assert.equal(cancelledCall, "visit-42");
	assert.equal(stream.body?.locked, false);
	await assert.rejects(
		cancelled(events(snapshot, invitation), resolved, resolved),
	);
	await assert.rejects(
		cancelled(
			events(snapshot, invitation, ended.replace("ended", "routing"), ended),
			resolved,
			resolved,
		),
	);
});
