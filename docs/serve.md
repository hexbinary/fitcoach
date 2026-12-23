# Running `fitcoach serve`

The phone app and the laptop pages reach your data through `fitcoach serve`
(ADR-0005). It listens on this computer only. `tailscale serve` passes
requests from your own devices to it, and it lets in only your Tailscale
login.

## Once

1. Tailscale is installed on this computer and the phone, signed in to the
   same account, with HTTPS certificates turned on for the tailnet.
2. Try it by hand:

   ```sh
   fitcoach serve --owner you@example.com
   ```

   It says `{"listening":"127.0.0.1:4747",...}`. In another terminal,
   `curl -s localhost:4747/api/health` answers.
3. Bring your devices to it:

   ```sh
   tailscale serve --bg --https=443 http://127.0.0.1:4747
   ```

   `tailscale serve status` shows the address, such as
   `https://your-mac.your-tailnet.ts.net`. That address goes in the phone
   app's settings. **Never** use `tailscale funnel`: it would put your data
   on the internet. The server refuses funnel requests anyway.
4. Start it at login with launchd: save the file below as
   `~/Library/LaunchAgents/fitcoach.serve.plist`, with your login and the
   path to `fitcoach`, then
   `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/fitcoach.serve.plist`.

   ```xml
   <?xml version="1.0" encoding="UTF-8"?>
   <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
   <plist version="1.0">
   <dict>
     <key>Label</key><string>fitcoach.serve</string>
     <key>ProgramArguments</key>
     <array>
       <string>/path/to/fitcoach</string>
       <string>serve</string>
       <string>--owner</string>
       <string>you@example.com</string>
     </array>
     <key>RunAtLoad</key><true/>
     <key>KeepAlive</key><true/>
     <key>StandardOutPath</key><string>/tmp/fitcoach-serve.log</string>
     <key>StandardErrorPath</key><string>/tmp/fitcoach-serve.log</string>
   </dict>
   </plist>
   ```

## Who gets in

- A request through Tailscale carries the sender's login, which Tailscale
  sets and cannot be faked from outside. Only `--owner` is let in.
- A request from this computer itself carries none, and is let in: anything
  running here can read the data folder already.
- A request through a proxy without a login (a tagged device), from a funnel,
  or asking for another host name is refused.

## The laptop pages

Open the same address in a browser: `http://localhost:4747` on this
computer, or the Tailscale address from another. The pages only read.

| Page | What |
|---|---|
| `/` | Strength and physio sessions, newest first, each set in one line. `?shown=40` shows more |
| `/exercises` | The catalog, with when each was last done |
| `/exercises/{id}` | How to do it, a clinician's instruction word for word, its pictures, the [suggested next weight](next-weight.md), its heaviest set over time, and every session it was done in |
| `/plans` | Plans from today on, and the most recent earlier ones |

The first page also says when watch data has stopped coming in: when
neither today nor yesterday has any, with the last upload to Garmin and which device
it came from. `fitcoach status` has the same under `watch`. If fitcoach itself
has not synced since, it says that instead.

They run no scripts and load nothing from other sites.

## What the API answers

All JSON, as the commands give it. Errors are the same objects as on stderr,
with 422 for what was asked and 500 for the program's own failures.

| Route | What |
|---|---|
| `GET /api/health` | Version, records, last sync |
| `GET /api/today?date=YYYY-MM-DD` | That day's plans, recent plans to start again from, and the catalog with each exercise's last two sessions, and [suggested next weights](next-weight.md) |
| `PUT /api/logs/{id}` | A log: `{"saved_at": "...", "value": {...}}`. Sending it again is harmless |
| `PUT /api/plans/{id}` | A planned session, the same way |
| `PUT /api/media/{sha256}.{ext}` | An image or video the athlete made; refused if the checksum doesn't match |
| `GET /api/media/{sha256}.{ext}` | A stored file |
