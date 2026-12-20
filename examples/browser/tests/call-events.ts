import assert from "node:assert/strict";

function callId(call: unknown): string {
	assert.ok(
		typeof call === "object" &&
			call !== null &&
			"id" in call &&
			typeof call.id === "string",
	);
	assert.match(call.id, /^[a-zA-Z0-9_-][a-zA-Z0-9._-]{0,127}$/);
	return call.id;
}

/** Rejects any other update of the call, because it means that the app lost the destination choice. */
function ended(event: unknown, id: string): boolean {
	assert.ok(typeof event === "object" && event !== null && "event" in event);
	if (event.event !== "updated" || !("call" in event)) return false;
	const call = event.call;
	if (callId(call) !== id) return false;
	assert.ok(
		typeof call === "object" &&
			call !== null &&
			"state" in call &&
			call.state === "ended",
	);
	return true;
}

async function read(
	response: Response,
	trial?: {
		dial: () => Promise<void>;
		choose: (id: string) => Promise<void>;
		ended?: boolean;
	},
): Promise<readonly string[]> {
	assert.equal(response.headers.get("content-type"), "application/x-ndjson");
	assert.ok(response.body);
	const reader = response.body.getReader();
	const decoder = new TextDecoder("utf-8", { fatal: true });
	let buffer = "";
	async function line(): Promise<unknown> {
		while (!buffer.includes("\n")) {
			const chunk = await reader.read();
			if (chunk.done) throw new Error("Incomplete call notification.");
			assert.ok(chunk.value.byteLength <= 65536 - buffer.length);
			buffer += decoder.decode(chunk.value, { stream: true });
		}
		const end = buffer.indexOf("\n");
		const json = buffer.slice(0, end);
		buffer = buffer.slice(end + 1);
		return JSON.parse(json);
	}
	try {
		const first = await line();
		assert.ok(
			typeof first === "object" &&
				first !== null &&
				"event" in first &&
				first.event === "snapshot" &&
				"calls" in first &&
				Array.isArray(first.calls) &&
				first.calls.length <= 8,
		);
		const ids = first.calls.map(callId);
		assert.equal(new Set(ids).size, ids.length);
		if (!trial) return ids;
		assert.deepEqual(ids, []);
		await trial.dial();
		const next = await line();
		assert.ok(
			typeof next === "object" &&
				next !== null &&
				"event" in next &&
				next.event === "incoming" &&
				"call" in next,
		);
		const call = next.call;
		assert.ok(
			typeof call === "object" &&
				call !== null &&
				"number" in call &&
				call.number === "100" &&
				"state" in call &&
				call.state === "awaiting_destination",
		);
		const id = callId(call);
		await trial.choose(id);
		let open = trial.ended === true;
		while (open) open = !ended(await line(), id);
		return [id];
	} finally {
		try {
			await reader.cancel();
		} finally {
			reader.releaseLock();
		}
	}
}

export function callIds(response: Response): Promise<readonly string[]> {
	return read(response);
}

export async function incoming(
	response: Response,
	dial: () => Promise<void>,
	choose: (id: string) => Promise<void>,
): Promise<string> {
	const [id] = await read(response, { dial, choose });
	assert.ok(id);
	return id;
}

/** Cancels the delegated call and keeps the stream open until the server reports its end. */
export async function cancelled(
	response: Response,
	dial: () => Promise<void>,
	cancel: (id: string) => Promise<void>,
): Promise<string> {
	const [id] = await read(response, { dial, choose: cancel, ended: true });
	assert.ok(id);
	return id;
}
