# ADR-0007: Images and videos are files kept by checksum; deleting on purpose is one audited command

- **Status:** accepted (2026-12-22)
- **Decides:** how images and videos are stored and attached, and how anything in the raw store can be deleted on purpose.
- **Completes:** ADR-0001 §3, which left deleting on purpose to be designed when it was needed.

## Context

- **Exercises need pictures and videos:** how it's done, the setup, a clinician's handout.
- **A logged workout needs them too:** a video of a set, to check form.
- **Videos are large.** A 30-second phone clip in 4K is around 200 MB. `raw.db` holds every other original in a few tens of MB.
- **Media from elsewhere has licences.** Open exercise libraries license each image or video separately, often requiring credit. One widely used library warns that its images are not cleared at all.
- **A form-check video is among the most personal things the app will hold,** and the thing people will most likely want gone for good. The raw store can't delete anything yet.

## Decision

### 1. Each file is stored once, under its checksum
- In the data folder: `media/<first two hex digits>/<sha256>.<ext>`. The same file added twice is stored once.
- A file is never changed. Reading checks it against its name, and `fitcoach verify` checks them all.
- Thumbnails and other copies made from it are a cache, rebuilt when missing. They are not original data.

### 2. What a file is, is entered data
A version of kind `media` (ADR-0004), with the checksum as its item:
- type, size, and for images and videos their dimensions and length;
- when it was taken, and who added it;
- for anything not made by the athlete: **licence, author and source, all required.** Media from elsewhere without them is refused.

### 3. Attached by reference, with a role
- A catalog exercise lists media with a role: `demonstration`, `setup` or `handout`.
- A strength log, an exercise in it, or one set lists media with a role such as `form_check`.
- An attachment names a checksum. Removing an attachment is a new version of what holds it; the file stays until it is deleted on purpose.

### 4. Sent from the phone in a form that's practical to keep
- The phone converts videos to 1080p HEVC before sending, and keeps photos as taken.
- The Rust core computes the checksum on the phone. An upload can resume, and sending a file twice is harmless.
- The server refuses a file whose content doesn't match its checksum.

### 5. Deleting on purpose: `fitcoach forget`
For anything in the raw store, from one log to a source's whole history:
- **Only by an explicit command,** never by a sync or a rebuild.
- It shows what it will remove and asks for confirmation.
- In one transaction it removes the matching `fetch` rows, and each content no longer referenced by any row. The append-only triggers are lifted only inside that transaction, and only by this command.
- It removes the media files no longer referenced.
- It writes what was forgotten, when and why to a new table, `forgotten`: source, kind, item and checksum, **never the content.** A later fetch of the same item from Garmin or Peloton is skipped while it is listed there.
- It ends with a rebuild, so nothing built from the deleted data remains.

**Backups made earlier still hold what was deleted.** `forget` says so and names them. Deleting those too is the athlete's choice.

## Alternatives

| Option | Why not |
|---|---|
| Media inside `raw.db` | One file growing by gigabytes; slower backups and checks of everything else |
| Original 4K video | Ten times the space for a form check, which doesn't need it |
| Hiding instead of deleting | The data is still there, and the person asked for it to be gone |
| Deleting by editing the database by hand | No record, no rebuild, and easy to remove the wrong thing |

## Consequences
- The data folder gets `media/`. **A backup is `raw.db` plus `media/`;** the backup command copies new files each time.
- The raw store's move to version 2 for S1 (the `entered` source) also adds the `forgotten` table. There is one move, not two.
- Media fixtures for tests are generated, never photos or videos of a person.
- The server shows media only to the owner, as it does everything else (ADR-0005).
