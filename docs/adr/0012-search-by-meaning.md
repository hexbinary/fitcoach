# ADR-0012: Search goes by words and by meaning, and a small model puts the results in order

- **Status:** accepted (2026-12-24)
- **Decides:** how a question in everyday words finds a passage in scientific ones, which models do it, and where they run.
- **Replaces:** in ADR-0010 §4, "there is no model" and "embeddings are added only if the search evals show the need". The rest of ADR-0010 stands.

## Context

The library mixes lay and scientific language, and so do the questions. Search by words needs the author's own.

Tried on 28 published papers and video summaries, with 40 everyday questions, on an Intel Mac from 2019:

| Search | Right document in the first five | Right document first |
|---|---|---|
| Words | 24 of 40 | 13 |
| Meaning | 34 | 21 |
| Both, merged | 34 | 20 |
| **Both, merged, then reordered by a second model** | **37** | **31** |
| Words, after the question was put in the field's terms | 40 | 38 |

This is a small test. The questions, and the last row's rewording, were written by someone who had read the papers. It says which way to go, not how good search will be.

## Decision

### 1. Three steps
1. **Find by words,** as now. This catches exact names: a drug, a lab test, an author.
2. **Find by meaning.** A model turns each passage into a list of numbers, a vector, and similar meanings get similar ones. The question is compared with every passage on the shelf.
3. **Put in order.** The two lists are merged by rank. A second model reads the best 20 passages next to the question, and the first five are shown.

ADR-0010's limits stay: five passages, at most two from one document.

### 2. The models
| Step | Model | Download | Licence |
|---|---|---|---|
| Meaning | `ibm-granite/granite-embedding-small-english-r2` | 99 MB | Apache 2.0 |
| Order | `cross-encoder/ettin-reranker-32m-v1` | 128 MB | Apache 2.0 |

Both read English only. They are not chat models: one gives a vector, the other a score. This keeps to "code computes, Claude judges", because they only choose what to show.

### 3. They run in the program, on this computer
- In Rust, with `candle`. It ran well on the Intel Mac, and needs no server and no graphics card. Apple Macs and Linux are supported by it, but not tried yet.
- **No text leaves the computer,** for either shelf.
- `fitcoach models get` downloads them once into the data folder, from a fixed version, and checks each file's checksum. Nothing is downloaded unasked. `backup` leaves them out, as they can be fetched again.

### 4. Vectors are derived, and as private as the text
- They are in `fitcoach.db`, each with its model's version. There is no vector database: comparing a question with a few thousand passages takes milliseconds.
- A vector is kept by its passage's checksum, so a rebuild makes only the missing ones. Another model version makes all of them again.
- **The shelves stay apart.** Only the vectors of the shelves asked for are read.
- `forget` removes and overwrites them with the text. Vectors can give away what a text was about.

### 5. Without the models, search still works
It then goes by words, as today. Every answer says how it searched: `words`, or `words_and_meaning`. If some passages have no vector yet, it says how many.

### 6. The nearest passage is not always an answer
Search by meaning always finds something, even when the library has nothing on the subject. So:
- Results are "the closest passages", never "the answer".
- The second model's score decides what is too far off to show. Where that line lies is measured in the evals, with questions the library can't answer. Until it is set, nothing is hidden and the answer says so.

### 7. Claude can ask again in other words
In the test this helped most. B5a's search tool will tell Claude to try the field's terms when the first results are weak, and to say "I found nothing", not "there is nothing". It can also see the titles on the published shelf, to learn the library's own words.

### 8. What it costs
| | Measured on the 2019 Intel Mac |
|---|---|
| Making vectors, 328 passages | 24 s, once |
| A question | about 0.7 s to order 20 passages, and up to a second to load both models |
| Memory while searching | under 1 GB |
| Packages added to the build | about 100 |

A program that keeps running, such as `serve`, loads the models once. The code gets its own crate, `crates/meaning`, so nothing else depends on `candle`.

### 9. How it is tested
- `make check` and CI never download a model. They use a stand-in with fixed vectors to test merging, limits, shelves, `forget`, rebuilding, and searching without models.
- `make search-eval` runs the real models on the public invented library, with more everyday questions and some that have no answer.
- The 40 questions stay in the owner's private repository. Built well, search gives at least 36 of 40 there.

## Alternatives

| Option | Why not |
|---|---|
| Words alone, with Claude rewording | As good in the test, but only when a model rewords well, and no help to a person who searches |
| Meaning without the second model | Simpler. The right document came first 21 times, not 31 |
| Larger embedding models (GTE ModernBERT, Harrier 270M) | No better in a test on public nutrition papers, and 3 to 5 times slower |
| Qwen3 0.6B | About 4 seconds a passage, and 6 GB of memory |
| EmbeddingGemma 2 | `candle` has no support for it |
| A larger second model (GTE reranker) | One more right answer in 40, at 4.6 seconds a question |
| ONNX Runtime | No longer built for Intel Macs |
| Qdrant or another vector database | A second service to run and back up, for a few thousand passages |
| Embeddings from an online service | Sends the athlete's records out |

## Consequences
- The first search after adding a book waits for its vectors, or goes by words until they are made. `document add` makes them at once if the models are there.
- Books must be tested again: many similar passages will compete for five places.
- Another language needs other models.
- Two more things can go out of date. A new model is a new version here, tried on the same questions first.
