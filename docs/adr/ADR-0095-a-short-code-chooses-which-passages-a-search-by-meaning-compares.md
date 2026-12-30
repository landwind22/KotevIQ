---
status: accepted
date: 2026-12-30
decision-makers: AI agent, for the repository owner to review
---

# A short code chooses which passages a search by meaning compares

## Context and Problem Statement

A search by meaning compared the question with the vector of every passage. A vector is 1,024 numbers of 4 bytes
([ADR-0057](ADR-0057-adopt-bge-m3-for-local-semantic-search.md)), so 200,000 passages are 781 MiB, all of it encrypted.
The store kept a page cache of 1 GiB on each connection to read them once and no more.

That did not help the app. It records each search, and SQLite empties the page cache of a reader after each write of
another connection. With one audit entry before each search, a search took 3.3 to 3.9 seconds, and the target is one
second (G-29). The speed test wrote nothing between its searches, took 0.4 seconds and passed.

How does a search in a large archive stay under a second, with the vectors on the disk and nothing new to install?

## Considered Options

- Keep all vectors in the memory of the app. That is another 781 MiB on a laptop that also runs a language model, and the
  lock of the app would have to clear them.
- Record searches somewhere else, or later. The audit entry is the reason that nobody can search unseen, and other writes
  empty the cache too.
- Shorten the vectors to 256 numbers. `bge-m3` was not trained for that, and ADR-0057 rejected it.
- An index of neighbours, such as HNSW. The pinned sqlite-vec 0.1.9 has none, so it needs a new library, and it has to
  forget a removed file completely
  ([ADR-0084](ADR-0084-the-index-holds-only-what-the-allowed-files-show-now.md)).
- One bit for each number, to choose candidates, and the whole vectors of those only.

## Decision Outcome

Chosen option: one bit for each number, and then the whole vectors.

1. `chunk_code` holds 128 bytes for each passage: 1 where the number is above zero, and 0 where it is not. At 200,000
   passages that is about 28 MiB. `chunk_vector` holds the whole vectors, as an ordinary table.
2. A search reads every code, and takes the passages whose codes differ least from the code of the question. It takes 500,
   or twice the number asked for when that is more. Then it compares their whole vectors, and orders them by that.
3. In an archive of 500 passages or fewer, every passage is compared in full, as before.
4. Both tables lose a row with its passage, and `secure_delete` overwrites it.
5. The page cache of each connection goes from 1 GiB to 64 MiB, and opening the store reads no vectors ahead.

Published measurements say what this costs. On one benchmark, `bge-m3` scored 59.77 with whole vectors, 55.37 with codes
alone, and 59.62 with codes and a second look at the best 100 ([HAKARI-Bench](https://arxiv.org/abs/2606.22778), a
preprint, nDCG@10, read on 30 December 2026). KotevIQ looks at 500.

Nobody has measured it on an archive of KotevIQ yet. The test compares the two ways of searching over made-up vectors,
which proves that the search is put together correctly, and not how often a real passage is missed. The past bids of a
pilot can show that.

## Consequences

- Good, because a search by meaning in 200,000 passages takes 0.26 seconds at the 95th percentile and 0.12 in the middle,
  each after a write, on one Linux PC in a debug build. The first search after opening the store takes 0.2 to 0.4.
- Good, because the store needs up to 1.9 GiB less memory.
- Good, because the app needs no new library. sqlite-vec 0.1.9 has the functions for the codes.
- Neutral, because the codes add 3% to the size of the vectors on the disk.
- Bad, because a passage can be missed when its code is far and its vector is near. The search by words does not depend
  on codes, and the two lists are merged.
- Bad, because the time still grows with the archive. A million passages would take about five times as long.
- Bad, because the first start after the update moves the vectors. For 200,000 passages that took 110 seconds, once. No
  release exists yet, so no customer has such a store.

## Confirmation

- `search_p95_over_200_000_vector_chunks_stays_under_one_second` writes an audit entry before each of its 100 searches,
  and so does the test of the search by words.
- `search_reopened_vector_index_answers_the_first_query_under_one_second`.
- `fr_13_a_search_by_meaning_finds_what_a_comparison_with_every_passage_finds`.
- `migration_0034_keeps_each_vector_and_writes_its_signs_as_a_code`.
- `a_file_that_leaves_the_index_leaves_no_word_and_no_vector_of_it_behind` for the rows. That the bytes are overwritten rests
  on `secure_delete`: the store refuses to open without it.
