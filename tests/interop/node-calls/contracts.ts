function identifier(value: unknown): string {
	if (
		typeof value !== "string" ||
		value.length < 1 ||
		value.length > 128 ||
		value === "." ||
		value === ".." ||
		!/^[A-Za-z0-9._-]+$/.test(value)
	) {
		throw new Error("invalid resource identifier");
	}
	return value;
}

export function target(value: string | undefined): string {
	if (value === undefined || value.length > 4096) {
		throw new Error("local server address is required");
	}
	const address = new URL(value);
	if (
		address.protocol !== "http:" ||
		!["127.0.0.1", "localhost", "[::1]"].includes(address.hostname) ||
		address.port === "0" ||
		address.username !== "" ||
		address.password !== "" ||
		address.pathname !== "/" ||
		address.search !== "" ||
		address.hash !== ""
	) {
		throw new Error("invalid local server address");
	}
	return address.origin;
}

export type Call = {
	readonly id: string;
	readonly from: string;
	readonly caller: string;
	readonly number: string;
	readonly state: "calling" | "ended";
};

export function call(value: unknown): Call {
	if (
		typeof value !== "object" ||
		value === null ||
		!("id" in value) ||
		!("from" in value) ||
		typeof value.from !== "string" ||
		!("caller" in value) ||
		typeof value.caller !== "string" ||
		!("number" in value) ||
		typeof value.number !== "string" ||
		!("state" in value) ||
		(value.state !== "calling" && value.state !== "ended")
	) {
		throw new Error("Unexpected call response");
	}
	return {
		id: identifier(value.id),
		from: value.from,
		caller: value.caller,
		number: value.number,
		state: value.state,
	};
}
