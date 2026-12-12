import assert from "node:assert/strict";
import test from "node:test";
import { call, target } from "./contracts.ts";

await test("a call response preserves the app ID and the two dialed numbers", (): void => {
	const value = {
		id: "visit-9",
		from: "101",
		caller: "101",
		number: "102",
		state: "calling",
	};
	assert.deepEqual(call(value), value);
	for (const invalid of [
		null,
		{ ...value, id: "../visit" },
		{ ...value, id: ".." },
		{ ...value, from: 101 },
		{ ...value, caller: null },
		{ ...value, number: false },
		{ ...value, state: "Up" },
	]) {
		assert.throws((): void => {
			call(invalid);
		});
	}
});

await test("the call test uses a local address without credentials", (): void => {
	assert.equal(target("http://127.0.0.1:8088"), "http://127.0.0.1:8088");
	for (const invalid of [
		undefined,
		"http://example.com",
		"http://127.0.0.1.evil.test",
		"http://user:secret@127.0.0.1",
		"http://127.0.0.1/calls",
		"http://127.0.0.1?token=secret",
	]) {
		assert.throws((): void => {
			target(invalid);
		});
	}
});
