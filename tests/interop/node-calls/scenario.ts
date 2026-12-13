import assert from "node:assert/strict";
import { callIds } from "../../../examples/browser/tests/call-events.ts";
import { call, target } from "./contracts.ts";

const address = target(process.env.RUSTERISK_ACTUAL_URL);
const signal = AbortSignal.timeout(5000);
const authorization = `Basic ${Buffer.from("desk:desk-pass").toString("base64")}`;

function request(
	path: string,
	method: string = "GET",
	body?: string,
): Promise<Response> {
	return fetch(address + path, {
		method,
		headers: { authorization, "Content-Type": "application/json" },
		redirect: "error",
		signal,
		...(body === undefined ? {} : { body }),
	});
}

async function active(): Promise<readonly string[]> {
	const response = await request("/events");
	assert.equal(response.status, 200);
	return callIds(response);
}

const numbers = { from: "101", number: "102" };
const id = "node-call";
const path = `/calls/${id}`;
const dial = JSON.stringify(numbers);
const expected = { id, ...numbers, caller: numbers.from, state: "calling" };

assert.deepEqual(await active(), []);
const denied = await request(
	path,
	"PUT",
	JSON.stringify({ ...numbers, number: "901" }),
);
assert.equal(denied.status, 403);
await denied.body?.cancel();
try {
	for (const method of ["PUT", "PUT", "GET"]) {
		const response = await request(
			path,
			method,
			method === "PUT" ? dial : undefined,
		);
		assert.equal(response.status, 200);
		assert.deepEqual(call(await response.json()), expected);
		assert.deepEqual(await active(), [id]);
	}
} finally {
	assert.equal((await request(path, "DELETE")).status, 204);
}
assert.equal((await request(path, "DELETE")).status, 204);
const replay = await request(path, "PUT", dial);
assert.equal(replay.status, 200);
assert.deepEqual(call(await replay.json()), { ...expected, state: "ended" });
assert.deepEqual(await active(), []);
