import type { ConnectionOptions } from "./phone.ts";

export function localPhone(
	origin: string,
	number: string | undefined,
	password: string | undefined,
): { account: ConnectionOptions; destination: string } {
	const url = new URL(origin);
	if (
		url.origin !== origin ||
		url.hostname !== "127.0.0.1" ||
		url.protocol !== "http:" ||
		(number !== "101" && number !== "102") ||
		!password
	)
		throw new Error("Start the local demo and open its phone address.");
	return {
		account: {
			address: `sip:${number}@localhost`,
			username: number,
			password,
			iceServers: [],
			server: `ws://${url.host}/ws`,
		},
		destination: `sip:${number === "101" ? "102" : "101"}@localhost`,
	};
}
