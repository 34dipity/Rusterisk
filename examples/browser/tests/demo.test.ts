import assert from "node:assert/strict";
import test from "node:test";
import { localPhone } from "../src/demo-phone.ts";

await test("each demo tab registers its own number and calls the other phone", (): void => {
	const origin = "http://127.0.0.1:3010";
	for (const [number, peer] of [
		["101", "102"],
		["102", "101"],
	] as const) {
		const { account, destination } = localPhone(origin, number, "sample");
		assert.deepEqual(account, {
			address: `sip:${number}@localhost`,
			username: number,
			password: "sample",
			iceServers: [],
			server: "ws://127.0.0.1:3010/ws",
		});
		assert.equal(destination, `sip:${peer}@localhost`);
	}
	assert.throws((): void => {
		localPhone("http://example.org", "101", "sample");
	});
	assert.throws((): void => {
		localPhone(origin, "901", "sample");
	});
	assert.throws((): void => {
		localPhone(origin, "101", undefined);
	});
});
