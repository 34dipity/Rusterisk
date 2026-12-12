import assert from "node:assert/strict";
import test from "node:test";
import { application, call, endpoint, target } from "./contracts.ts";

await test("endpoint snapshots validate remote fields and keep only contract data", (): void => {
	assert.deepEqual(
		endpoint({
			technology: "PJSIP",
			resource: "phone",
			state: "online",
			channel_ids: ["call"],
			extra: "ignored",
		}),
		{
			technology: "PJSIP",
			resource: "phone",
			state: "online",
			channel_ids: ["call"],
		},
	);
	assert.equal(
		endpoint({ technology: "PJSIP", resource: "phone", channel_ids: [] }).state,
		undefined,
	);
	for (const invalid of [
		null,
		[],
		{
			technology: "PJSIP",
			resource: "phone",
			state: "connected",
			channel_ids: [],
		},
		{ technology: "PJSIP", resource: "phone", channel_ids: [1] },
		{
			technology: "PJSIP",
			resource: "phone",
			channel_ids: Array.from({ length: 65 }, (): string => "call"),
		},
	]) {
		assert.throws((): void => {
			endpoint(invalid);
		});
	}
});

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

await test("comparison targets require an explicit local management address", (): void => {
	assert.equal(target("http://127.0.0.1:8088"), "http://127.0.0.1:8088");
	for (const invalid of [
		undefined,
		"http://example.com",
		"http://127.0.0.1.evil.test",
		"http://user:secret@127.0.0.1",
		"http://127.0.0.1/ari",
		"http://127.0.0.1?token=secret",
	]) {
		assert.throws((): void => {
			target(invalid);
		});
	}
});

await test("app snapshots validate membership arrays from the existing client", (): void => {
	assert.deepEqual(
		application({
			name: "compat-node",
			channel_ids: [],
			bridge_ids: [],
			endpoint_ids: [],
			device_names: [],
			events_allowed: [{ type: "StasisStart" }],
			events_disallowed: [],
		}),
		{
			name: "compat-node",
			channel_ids: [],
			bridge_ids: [],
			endpoint_ids: [],
			device_names: [],
			events_allowed: [{ type: "StasisStart" }],
			events_disallowed: [],
		},
	);
	for (const invalid of [
		null,
		{},
		{
			name: "compat-node",
			channel_ids: [1],
			bridge_ids: [],
			endpoint_ids: [],
			device_names: [],
		},
	]) {
		assert.throws((): void => {
			application(invalid);
		});
	}
});
