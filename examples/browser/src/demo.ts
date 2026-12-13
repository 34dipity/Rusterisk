import "./sip-license.ts";
import { microphone } from "./capture.ts";
import { startDemo } from "./demo-controls.ts";
import { localPhone } from "./demo-phone.ts";
import type { PhoneState } from "./phone.ts";
import { presentation } from "./presentation.ts";
import { SipPhone } from "./sip.ts";

function element<T extends Element>(selector: string, kind: new () => T): T {
	const node = document.querySelector(selector);
	if (!(node instanceof kind)) throw new Error("Missing demo control.");
	return node;
}

const page = element("main", HTMLElement);
const options = localPhone(
	location.origin,
	page.dataset.phone,
	page.dataset.password,
);
delete page.dataset.password;
const audio = element("#remote-audio", HTMLAudioElement);
const playback = element("#playback-help", HTMLParagraphElement);
const connection = element("#connection-status", HTMLParagraphElement);
const status = element("#call-status", HTMLSpanElement);
const problem = element("#problem", HTMLParagraphElement);
const reconnect = element("#connect", HTMLButtonElement);
const call = element("#call", HTMLButtonElement);
const answer = element("#answer", HTMLButtonElement);
const end = element("#hangup", HTMLButtonElement);

function message(value: string): void {
	problem.textContent = value;
	problem.hidden = !value;
}

function render(state: PhoneState): void {
	const view = presentation(state);
	if (connection.textContent !== view.connection)
		connection.textContent = view.connection;
	if (status.textContent !== view.call) status.textContent = view.call;
	reconnect.hidden = !view.connect;
	call.disabled = !view.dial;
	answer.disabled = !view.answer;
	end.disabled = !view.hangup;
	message(
		state.problem?.area === "connection"
			? "Check that the local server is running, then select Reconnect."
			: (state.problem?.message ?? ""),
	);
}

const port = new SipPhone({
	async attach(stream: MediaStream): Promise<void> {
		audio.srcObject = stream;
		try {
			await audio.play();
			if (audio.srcObject === stream) playback.hidden = true;
		} catch {
			if (audio.srcObject === stream) playback.hidden = false;
		}
	},
	clear(): void {
		audio.pause();
		audio.srcObject = null;
		playback.hidden = true;
	},
});

function failure(): void {
	message(
		"The phone could not complete the request. Reload the page to try again.",
	);
}

const actions = startDemo(port, microphone, options, render);
actions.ready.catch(failure);
for (const [button, action] of [
	[reconnect, actions.reconnect],
	[call, actions.call],
	[answer, actions.answer],
	[end, actions.hangup],
] as const) {
	button.addEventListener("click", (): void => {
		action().catch(failure);
	});
}
window.addEventListener("pagehide", (): void => {
	actions.close().catch(failure);
});
window.addEventListener("pageshow", (event: PageTransitionEvent): void => {
	if (event.persisted) actions.reconnect().catch(failure);
});
element("#startup-help", HTMLParagraphElement).hidden = true;
