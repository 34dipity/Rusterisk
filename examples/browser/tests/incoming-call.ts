export interface CallCommand {
	path: string;
	method: "POST" | "PUT";
	body?: Readonly<Record<string, string>>;
}

export function recordingCommand(
	id: string,
	operation: "record" | "stop_recording",
): CallCommand {
	return {
		path: `calls/${encodeURIComponent(id)}/media`,
		method: "POST",
		body: { operation, name: "browser-known" },
	};
}

export function incomingCall(
	server: string | undefined,
	caseTimeoutMilliseconds: number,
	id: string,
): CallCommand {
	const target = server ?? "rusterisk";
	if (target !== "rusterisk" && target !== "asterisk") {
		throw new Error("Unknown browser verification server.");
	}
	const seconds = Math.ceil(caseTimeoutMilliseconds / 1000);
	if (
		!Number.isSafeInteger(caseTimeoutMilliseconds) ||
		seconds < 1 ||
		seconds > 3600
	)
		throw new Error("Invalid incoming call timeout for the browser case.");
	if (target === "rusterisk")
		return {
			path: `calls/${encodeURIComponent(id)}/destination`,
			method: "PUT",
			body: { destination: "102" },
		};
	const query = new URLSearchParams({
		endpoint: "PJSIP/bob",
		app: "calls",
		channelId: "browser-incoming",
		callerId: "100",
		timeout: String(seconds),
	});
	return { path: `channels?${query.toString()}`, method: "POST" };
}
