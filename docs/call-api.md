# Route one number through an app

Use the call API when an app needs to choose who answers a particular number or place calls.
The phone server handles ordinary numbers without consulting the app.
The [Rust client](rust-client.md) uses the same API.

## Delegate an incoming number

Append the following settings to a private copy of the [office example](../examples/office/rusterisk.toml).
Replace the passwords before starting the server.

```toml
[applications.desk]
password = "<desk-password>"
destinations = ["102"]
originate_from = ["101"]

[[routes]]
from = ["gateway"]
number = "5550102"
application = "desk"
destination = "101"
```

Calls to `5550102` from the gateway give `desk` a chance to select phone 102.
If the app has no open event stream, the server rings 101 immediately.
If the app connects but never chooses a destination, the server rings 101 after five seconds.
A disconnect during the wait also sends the call to 101.
Set `timeout` in the route to change the wait to between 1 and 300 seconds.
The original numbers `5550100` and `5550101` still call group 600 immediately.
Omit `originate_from` to give the app no permission to place calls.

## Delegate calls to the outside line

Name the app in a route to a trunk if it needs to see calls from a phone to outside numbers.

```toml
[[routes]]
from = ["101"]
prefix = "0"
trunk = "gateway"
application = "desk"
```

The app receives the number that phone 101 dialed and can choose the same number to let the call continue.
That choice needs no entry in `destinations`.
The app can also choose a permitted local number.
Every other outside number returns `403 Forbidden`.
If the app is offline or never chooses, the call continues to the trunk.

## Read events

The server publishes the [OpenAPI description](https://spec.openapis.org/oas/v3.2.0.html#media-type-object) at `GET /openapi.json`.
Use the default web address `http://127.0.0.1:8088` on the same computer or configure HTTPS.
Send one `Authorization` header with HTTP Basic credentials for the app.
Use a server process for the app.
The call routes reject requests with an `Origin` header or a query string.
Keep passwords out of URLs, logs, and browser scripts.

Open `GET /events` and keep reading the response.
The server sends one UTF-8 JSON object per line using [newline-delimited JSON](https://github.com/ndjson/ndjson-spec) and `Content-Type: application/x-ndjson`.
A new stream replaces the previous stream for the app.
Replacing a live stream keeps the original deadline for a pending choice.
After a disconnect, reconnecting leaves the fallback in place.
Each stream starts with the app's current calls.

```json
{"event":"snapshot","calls":[]}
```

Call `5550102` through the gateway while the stream is open.
An incoming event can look like the following example.

```json
{"event":"incoming","call":{"id":"b942ced3-ce04-4305-ad1f-8ca81bb9da39","from":"gateway","caller":"5551234","number":"5550102","state":"awaiting_destination"}}
```

Use `from` for the authenticated source.
Treat `caller` as display information.
The call ID stays with the call across transfers even when the phone dialogs change.
The `number` field keeps the original number.
When a phone transfers the call to an outside number, `destination` shows the number dialed on the phone.
For example, `destination` contains `901` when the [outside route](phone-settings.md) sends `5551200` to the gateway.
A failed transfer restores the original destination if the original pair resumes the call.
Use the ID from the event in place of `{id}` in each path.

## Answer a routing request

Send `PUT /calls/{id}/destination` with `Content-Type: application/json` and a permitted local number.

```json
{"destination":"102"}
```

Repeat the same choice after a lost response while the call is active.
The server rings the destination once.
A different choice or a choice after fallback returns `409 Conflict`.
An unauthorized destination returns `403 Forbidden`.
If the server lacks space to ring the selected phones, it returns `503 Service Unavailable`.
Retry the choice before the original deadline.
A retry leaves the deadline unchanged.
Hanging up while waiting cancels the request.

The stream sends `updated` events with a `call` object.
Use `GET /calls/{id}` to read a live call.
After the stream closes, reconnect and replace your live list with the first snapshot.
The server closes a stream when the reader falls behind.
The snapshot reports current calls and excludes past events.

A [fallback](adr/start-the-ring-timeout-when-the-fallback-becomes-due.md) can wait for a settings change to finish before the phones ring.
The ring timeout starts when the app deadline passes or the server detects the disconnect, whichever happens first.
If a slow reader loses the stream, the server selects the configured destination for each call awaiting a choice from that app.
Calls for other apps keep their own deadlines.
The server keeps any destination the app already chose.

At the deadline, `GET /calls/{id}` can report `routing` with the configured destination before the phones ring.
Reading the call leaves dialing and the ring timeout unchanged.

A forward or fallback can also wait for media from an earlier call to release enough slots.
Both waits count toward the ring timeout.
During either wait, [`state` is `routing`](adr/report-routing-before-the-phones-ring.md) and `destination` identifies the selected number.
The server reports `ringing` when it starts all calls in the group.
If the timeout expires before the group can ring, the attempt ends with congestion.
Use `DELETE /calls/{id}` to cancel the wait.

## Place and end a call

Choose a unique ID for each new call and save it before sending `PUT /calls/{id}`.
Use the same ID and JSON body for every retry.

```json
{"from":"101","number":"102"}
```

The server rings 101 first.
After 101 answers, the server calls 102 using the phone's routes.
If earlier calls are releasing slots, the server [keeps the source call](adr/keep-the-origin-call-while-its-destination-waits.md) while the destination waits.
For a trunk, the source phone's timeout limits the wait after pickup.
The API continues to show the number from the request.
The app needs permission for both numbers and the source must have a route to the dialed number.
The route must work without another app.

A successful response reports the call state.
The `calling` state means the server has started calling the source phone.
The `ringing` state means that the server has started calling the destination.
The `answered` state means that the destination answered.
The server reports `connected` when both phones [share the current bridge](adr/check-both-phones-on-the-current-bridge.md) and the server has accepted audio from each phone.
A call on hold can still show `connected`.
Check the sound received on both phones to confirm that both people can hear each other.
Send `DELETE /calls/{id}` to end the call.
A repeat deletion returns `204 No Content`.
Closing the event stream leaves connected calls running.

Reusing an ID with a different source or number returns [`409 Conflict`](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.10).
The check starts when the server prepares the first request, before it writes the reservation.
A matching retry can return `ended` for a recently completed call.
The server reserves the ID in its data directory before calling a phone.
If another call takes the last free slot during storage, the server returns [`503 Service Unavailable`](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.6.4).
Retry with the same ID, source, and number.
The server checks the app's current permissions before dialing.

Send `DELETE /calls/{id}` to [cancel a pending call](adr/cancel-prepared-calls-before-dialing.md).
The server cancels all requests it has already prepared for the same app and ID before it returns [`204 No Content`](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.3.5).
If storage finishes later, the cancelled requests return `409 Conflict` without ringing a phone.
Read the `message` field in the JSON response for the reason.
A hangup keeps any reservation the server wrote to storage.
Deleting an unknown ID leaves it available for future requests.

The server keeps up to 1,024 pending reservations and completed results in memory.
After a restart or after the server drops a cached entry, a retry of a reserved ID returns `409 Conflict` and causes no new call.

## Use audio and keypad tones

Set `media = true` in the app table before the call to grant access to audio and keypad events.
Keep the permission off for routing alone.
Enabling media during a reload leaves calls that started without access unchanged.
After a [transfer](adr/keep-app-media-settings-through-call-handoffs.md), the original call settings, the surviving phone's settings, and the current app settings must all grant access.

On an answered call, send one JSON object to `POST /calls/{id}/media` for each action.
A `202 Accepted` response confirms acceptance.
Repeating a media request can repeat the action.

Send digits to the destination phone with `{"operation":"send_digits","side":"destination","digits":"11"}`.
For incoming tones, read `digit` events with `id`, `side`, `digit` and `duration_ms`.
To play `sounds/welcome.wav` from the data directory to the source phone, send `{"operation":"play","side":"source","sound":"welcome"}`.
The server queues sounds for each phone in the order it accepts the requests.
Use `"side":"destination"` to play a sound to the other phone.
The server can accept a request before it opens the sound file.
If the file is missing, the server [tries the next sound](../crates/server/tests/sip_call/phone_media.rs).

Send `{"operation":"hold","side":"destination","sound":"music"}` to take the destination phone out of the conversation and repeat `sounds/music.wav` there.
Leave out `sound` for a silent hold.
Send `{"operation":"resume","side":"destination"}` to bring the person back.
You can send both requests again after a lost response.
Keep the event stream open during a hold.
The server [ends the hold](adr/hold-one-person-while-the-app-listens.md) when the stream closes or a phone transfers the call.
It refuses `play` for a held person.

Send `{"operation":"record","name":"desk-test"}` to record both sides and `{"operation":"stop_recording","name":"desk-test"}` to finish.
While the call is active, wait for `recording_finished` with the matching ID and name and check `stored` before starting another recording.

A [transfer](adr/deliver-recording-results-to-the-original-app-call.md) ends recording on the original bridge.
The result uses the same call ID while the call remains active and the app has media access.
Start another recording for the new pair after the destination answers.
The [transfer test](../crates/server/tests/sip_transfer/recording_handoff.rs) checks the signal in each audio file.

Use the [management client](../crates/cli/README.md) to archive a recording.
