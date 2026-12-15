# Strava API terms and this project

Research of 2026-12-14 against the [Strava API Agreement](https://www.strava.com/legal/api) and [API Policy](https://www.strava.com/legal/api_policy), both effective 2026-06-01. The Agreement incorporates the Policy; the Agreement controls in a conflict.

This is a reading of the text, not legal advice. For a definite answer, ask Strava's developer team in writing.

## Question
If fitcoach stores no activities from Strava, can a small connector fetch just a few scores (Relative Effort / `suffer_score`) for the app?

## Answer: no
The rules cover Strava data and anything derived from it, not just copying whole activities. Each of these rules it out on its own:

1. **AI use (Policy s.5.3, decisive).** Bans using Strava data "in connection with the development, training, evaluation, or operation of any AI Application". It names "ingestion into a context window or working memory" outright. It extends to data "derived from, aggregated from, anonymized from, or generated using Strava Data". A coach model that sees a suffer score, or a fitness number built from one, is operating an AI application on Strava data.
   - s.5.10: no disclosure to AI application providers or model developers "even if a user of your Developer Application consents".
2. **Seven-day cache (Policy s.6.2).** "You may not retain Strava Data in your cache for longer than seven (7) days." A fitness model needs years of daily load (the 42-day CTL alone needs six weeks), so the metric can't be built from Strava honestly.
   - s.5.5: no Strava data in any persistent index (vector stores, search indexes, archives).
   - s.6.4: keep data only as long as needed for the purpose it was obtained for.
3. **No combining (Policy s.5.4).** Bans combining Strava data with other customer data. Mixing suffer scores into Garmin and Peloton load is exactly that.
4. **Likely also:**
   - s.5.8 limits apps to functionality "not substantially duplicative" of Strava's (a Relative Effort equivalent may fall here).
   - s.5.2 and the Agreement's summary: no apps that "compete with or replicate Strava functionality"; no benchmarking or competitive analysis.
   - s.5.6: no derivative works of the API materials.

## The one allowed route
Policy s.3.5: a paying Strava subscriber may connect their own AI application to **Strava's official MCP server**, for personal use only. It is "not authorized for ... any commercial or third-party access". s.5.16(b) bans running your own MCP server or agent interface over Strava data.

That allows looking at your own Relative Effort in a personal AI chat. It doesn't allow building it into an app, and certainly not a published one.

## Consequences for fitcoach
- No Strava connector of any kind.
- Training load is computed from our own HR data with a published formula ([training-load.md](training-load.md)).
- **Do not calibrate the replacement against Strava's suffer scores**, even from an old local cache. That is reverse-engineering Strava's metric with Strava API data (s.5.2, s.5.6), and it would carry Strava's metric into code meant for publication.
- fitcoach-v2 as built (Strava activities stored indefinitely, Strava-derived numbers sent to the coach model) conflicts with s.5.3 and s.6.2 under the June 2026 terms. That's a further reason for a clean cut.

## Other clauses worth knowing
- Display only to the user the data belongs to (Policy s.2.3).
- Delete on request, revocation or account deletion within 30 days (s.7.4), with written confirmation (s.2.5).
- Standard tier: up to 10 users for hobby projects; may require an active Strava subscription (s.3.3).
- Strava may start charging for API use with notice (s.3.2).
