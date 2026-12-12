import {
	type Capture,
	type ConnectionOptions,
	Phone,
	type PhonePort,
	type PhoneState,
} from "./phone.ts";

export interface DemoActions {
	readonly ready: Promise<void>;
	readonly call: () => Promise<void>;
	readonly answer: () => Promise<void>;
	readonly hangup: () => Promise<void>;
	readonly reconnect: () => Promise<void>;
	readonly close: () => Promise<void>;
}

export function startDemo<C extends Capture>(
	port: PhonePort<C>,
	acquire: () => Promise<C>,
	options: { account: ConnectionOptions; destination: string },
	render: (state: PhoneState) => void,
): DemoActions {
	const phone = new Phone(port, acquire, render);
	const register = (): Promise<void> => phone.connect(options.account);
	return {
		ready: register(),
		call: (): Promise<void> => phone.call(options.destination),
		answer: (): Promise<void> => phone.answer(),
		hangup: (): Promise<void> => phone.hangup(),
		reconnect: register,
		close: (): Promise<void> => phone.disconnect(),
	};
}
