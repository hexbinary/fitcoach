# ADR-0011: A result is copied as printed, checked against its page, and used once the athlete accepts it

- **Status:** accepted (2026-12-24)
- **Decides:** how lab results and body scans become values fitcoach can use, and how one test is followed over time.
- **Builds on:** ADR-0004 (entered data), ADR-0010 §6 (Claude reads, code checks, the athlete accepts).

## Context

Laboratories print the same things differently: other names, other units, other layouts. A parser for each would never be finished. Claude can read a page as an image, but can misread it. A wrong lab value that looks right is worse than none.

## Decision

### 1. One result is one entered item, kind `result`
| Field | |
|---|---|
| `test`, `value`, `unit`, `range`, `flag` | **As printed,** as text: `<5` and `Negative` are values too, and `5.60` keeps its zero |
| `date` | When it was measured or the sample was taken |
| `document`, `page` | Where it is printed. Without a document only when the athlete types it in |
| `standing` | `proposed`, `accepted` or `rejected` |

Its id is made from the document, page, test and date, so proposing a page twice gives the same items.

### 2. Only the athlete accepts
- What Claude enters is `proposed`. What the athlete types in is `accepted`.
- The athlete accepts, rejects or corrects. Each is a new version, so what was proposed stays on record.
- **A later proposal never changes a result the athlete has decided on.**
- Lists and history leave out what is not accepted, and say how many are waiting.
- As in ADR-0010 §7 this is a rule, not a lock: a Claude session that can run commands could claim to be the athlete.

### 3. Code compares each proposal with its page
The test's words must be in the page's text, and the value and the range exactly as printed: `5` is not found in `15`, nor `30-40` in `30-400`. Each result says how that went:

| Check | Means |
|---|---|
| `on_page` | All of it is there |
| `not_on_page` | Something is not, and which |
| `scan` | The page was recognised from an image, so finding it or not proves little |
| `no_text`, `no_document` | There is nothing to compare with |

**Accepting a whole document takes only the `on_page` ones.** The others have to be named one by one.

This catches invented and misread numbers. It does not catch a right number put beside the wrong test, so the athlete still compares with the page.

### 4. One test over time
- A small built-in list knows other names of common tests ("ALT", "Alanine Aminotransferase"), and units that can be converted. The factors come from molar masses, with each one tested.
- A test that is not on the list is followed by its exact name and unit.
- History gives each value as printed, and next to it in the unit of the newest one. When a unit can't be converted, it says so and does not guess.

### 5. No judgement
The laboratory's own flag and range are shown. fitcoach adds none, and does not say what a result means.

### 6. The commands
| Command | Does |
|---|---|
| `fitcoach result propose --file <json>` | Keeps rows read from a document, and checks them |
| `fitcoach result add --file <json>` | Keeps rows the athlete typed in |
| `fitcoach result list` | Accepted ones, or those waiting with `--standing proposed` |
| `fitcoach result accept`, `reject`, `correct` | The athlete's decision |
| `fitcoach result history <test>` | One test over time |

## Alternatives

| Option | Why not |
|---|---|
| Refuse a proposal that is not on its page | Text extraction has faults of its own. A right value would be lost with no way to accept it |
| Store numbers and units already converted | The conversion could be wrong, and the printed value would be gone |
| Accept with one tap on a page in the browser | Better, but the laptop pages are read only (ADR-0005). It needs its own decision |
| A full catalog such as LOINC | Tens of thousands of codes to choose between, for a few dozen tests |

## Consequences
- Forgetting a document does not forget the results taken from it. `forget` says how many there are.
- The list of names will miss some. Adding one is a line of code and a test.
- Results are worked out from the entered data when asked, like weeks and gaps (ADR-0009). There is no table.
