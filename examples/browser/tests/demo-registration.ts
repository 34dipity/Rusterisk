import assert from "node:assert/strict";
import { localPhone } from "../src/demo-phone.ts";
import { SipPhone } from "../src/sip.ts";

async function page(
	origin: string,
	path: string,
): Promise<ReturnType<typeof localPhone>> {
	const response = await fetch(origin + path);
	assert.equal(response.status, 200);
	const html = await response.text();
	const phone = /data-phone="([0-9]+)"/.exec(html)?.[1];
	const password = /data-password="([^"]+)"/.exec(html)?.[1];
	return localPhone(origin, phone, password);
}

const origin = process.argv[2];
assert.ok(origin);
const first = await page(origin, "/");
const second = await page(origin, "/102");
assert.equal(first.destination, second.account.address);
assert.equal(second.destination, first.account.address);
const events = {
	incoming: (): undefined => undefined,
	disconnected: (): void => {},
};
const audio = {
	attach(): Promise<void> {
		return Promise.reject(new Error("Registration must not request media."));
	},
	clear(): void {},
};
const caller = new SipPhone(audio);
const peer = new SipPhone(audio);
try {
	await caller.connect(first.account, events);
	await peer.connect(second.account, events);
} finally {
	await Promise.all([caller.disconnect(), peer.disconnect()]);
}
